//! Native solver attachment and isolated job supervision.
mod coverage;
use crate::options::{MinimumHallpasses, SatOpts};
use crate::prepared_input::{Error, SolverSnapshot};
use crate::sat_solver::{
    HardInfeasible, PlacementPins, RestrictedRooms, SatControl, SatProbe, generate_observed_schedule, maximize_coverage,
};
use crate::score::check_personal_placement;
use crate::solver::Schedule;
use crate::wire::solver_runs_client::SolverRunsClient;
use crate::wire::worker_command::Command;
use crate::wire::worker_event::Event;
use crate::wire::{Empty, ProposedPlacement, Snapshot, SolveJob, SolvePreview, SolveStatus, SolverWorker, WorkerEvent};
use coverage::diagnose;
use prost::Message;
use std::collections::BTreeSet;
use std::path::Path;
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tokio::process::Command as Process;
use tokio::sync::mpsc;
use tokio_stream::wrappers::ReceiverStream;
use tonic::transport::{ClientTlsConfig, Endpoint};
use tonic::{Request, Streaming};

pub fn run() -> Result<(), Error> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if let [mode, path] = args.as_slice()
        && mode == "__solve_job"
    {
        return run_job(Path::new(path));
    }
    tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build()?.block_on(serve(&args))
}

async fn serve(args: &[String]) -> Result<(), Error> {
    let [url, name, seconds, memory_mib] = args else {
        return Err("usage: marmot-solve SERVER WORKER MAX_SECONDS MAX_MEMORY_MIB".into());
    };
    let max_seconds = seconds.parse()?;
    let max_memory_bytes = memory_mib.parse::<u64>()?.checked_mul(1024 * 1024).ok_or("memory limit overflow")?;
    if max_seconds == 0 || max_memory_bytes == 0 || !Path::new("/proc/self/status").exists() {
        return Err("positive limits and a Linux process filesystem are required".into());
    }
    let credential =
        std::fs::read_to_string(std::env::var_os("MARMOT_WORKER_TOKEN_FILE").ok_or("set MARMOT_WORKER_TOKEN_FILE")?)?;
    let info = SolverWorker {
        name: name.clone(),
        max_seconds,
        max_memory_bytes,
        busy: false,
        active_run: None,
        engines: vec!["sat".into(), "search".into(), "dfs".into()],
    };
    let mut endpoint = Endpoint::from_shared(url.clone())?.connect_timeout(Duration::from_secs(10));
    if endpoint.uri().scheme_str() == Some("https") {
        endpoint = endpoint.tls_config(ClientTlsConfig::new().with_native_roots())?;
    }
    let shutdown = tokio::signal::ctrl_c();
    tokio::pin!(shutdown);
    loop {
        tokio::select! {
            signal = &mut shutdown => { signal?; return Ok(()); }
            result = attach(endpoint.clone(), info.clone(), credential.trim()) => {
                if let Err(error) = result { eprintln!("solver connection: {error}"); }
            }
        }
        tokio::select! {
            signal = &mut shutdown => { signal?; return Ok(()); }
            () = tokio::time::sleep(Duration::from_secs(2)) => {}
        }
    }
}

async fn attach(endpoint: Endpoint, info: SolverWorker, secret: &str) -> Result<(), Error> {
    let mut client = SolverRunsClient::new(endpoint.connect().await?).max_decoding_message_size(32 * 1024 * 1024);
    let (sender, receiver) = mpsc::channel(4);
    let name = info.name.clone();
    sender.send(WorkerEvent { event: Some(Event::Register(info)) }).await?;
    let mut request = Request::new(ReceiverStream::new(receiver));
    request.metadata_mut().insert("authorization", format!("Bearer {secret}").parse()?);
    let mut commands = client.attach(request).await?.into_inner();
    eprintln!("worker {name} registered");
    let heartbeats = sender.clone();
    let heartbeat = tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(15)).await;
            if heartbeats.send(WorkerEvent { event: Some(Event::Heartbeat(Empty {})) }).await.is_err() {
                break;
            }
        }
    });
    let result = async {
        while let Some(message) = commands.message().await? {
            let Some(Command::Run(job)) = message.command else {
                continue;
            };
            let report = match supervise(&job, &sender, &mut commands).await {
                Ok(report) => report,
                Err(error) => SolveStatus {
                    run: job.id.clone(),
                    phase: "failed".into(),
                    detail: error.to_string(),
                    terminal: true,
                    ..Default::default()
                },
            };
            sender.send(WorkerEvent { event: Some(Event::Status(report)) }).await?;
        }
        Ok(())
    }
    .await;
    heartbeat.abort();
    result
}

async fn supervise(
    job: &SolveJob,
    sender: &mpsc::Sender<WorkerEvent>,
    commands: &mut Streaming<crate::wire::WorkerCommand>,
) -> Result<SolveStatus, Error> {
    let limits = job.settings.as_ref().ok_or("missing job limits")?;
    let dir = tempfile::tempdir()?;
    let path = dir.path();
    std::fs::write(path.join("job"), job.encode_to_vec())?;
    let mut child = Process::new(std::env::current_exe()?)
        .args(["__solve_job"])
        .arg(path)
        .stdout(Stdio::null())
        .kill_on_drop(true)
        .spawn()?;
    let pid = child.id().ok_or("missing solver process ID")?;
    let start = Instant::now();
    let mut tick = tokio::time::interval(Duration::from_millis(100));
    let mut peak = 0;
    let mut resident = 0;
    let mut stop = None;
    let mut last_progress = Instant::now();
    let exit = loop {
        tokio::select! {
            result = child.wait() => break result?,
            command = commands.message() => match command?.and_then(|message| message.command) {
                Some(Command::Cancel(id)) if job.id.as_ref() == Some(&id) && stop.is_none() => {
                    stop = Some(("cancelled", Instant::now()));
                    std::fs::write(path.join("stop"), [])?;
                }
                None => return Err("server disconnected during solve".into()),
                _ => {}
            },
            _ = tick.tick() => {
                let (memory, maximum) = memory(pid);
                resident = memory;
                peak = peak.max(maximum).max(memory);
                let elapsed = start.elapsed();
                if stop.is_none() {
                    let reason = if memory >= limits.memory_bytes.saturating_sub(limits.memory_bytes / 10) { Some("memory-limit") }
                        else if elapsed >= Duration::from_secs(u64::from(limits.seconds)) { Some("time-limit") }
                        else { None };
                    if let Some(reason) = reason {
                        stop = Some((reason, Instant::now()));
                        std::fs::write(path.join("stop"), [])?;
                    }
                }
                if memory >= limits.memory_bytes || stop.is_some_and(|(_, since)| since.elapsed() >= Duration::from_secs(2)) {
                    child.start_kill()?;
                    break child.wait().await?;
                }
                if last_progress.elapsed() >= Duration::from_millis(500) {
                    last_progress = Instant::now();
                    let state = checkpoint(path).unwrap_or_default();
                    let probe = read_status(path, "probe").unwrap_or_default();
                    let progress = SolveStatus {
                        run: job.id.clone(), phase: stop.map_or_else(|| {
                            if state.phase.is_empty() { "solving".into() } else { state.phase }
                        }, |_| "stopping".into()),
                        elapsed_ms: elapsed.as_millis() as u64, memory_bytes: memory, peak_memory_bytes: peak,
                        completed_priority: state.completed_priority, detail: state.detail, best_score: state.best_score,
                        current_priority: probe.current_priority, probe_hallpasses: probe.probe_hallpasses,
                        sat_variables: probe.sat_variables, sat_clauses: probe.sat_clauses,
                        proven_score_prefix: state.proven_score_prefix,
                        ..Default::default()
                    };
                    let _ = sender.try_send(WorkerEvent { event: Some(Event::Status(progress)) });
                }
            }
        }
    };
    let mut outcome = checkpoint(path).unwrap_or_default();
    outcome.run.clone_from(&job.id);
    outcome.terminal = true;
    outcome.elapsed_ms = start.elapsed().as_millis() as u64;
    outcome.peak_memory_bytes = peak;
    outcome.memory_bytes = resident;
    outcome.phase = stop.map_or_else(
        || {
            if outcome.phase == "rejected" {
                "rejected".into()
            } else if exit.success() {
                "complete".into()
            } else if outcome.phase == "infeasible" {
                "infeasible".into()
            } else {
                "failed".into()
            }
        },
        |(reason, _)| reason.into(),
    );
    Ok(outcome)
}

fn memory(pid: u32) -> (u64, u64) {
    let text = std::fs::read_to_string(format!("/proc/{pid}/status")).unwrap_or_default();
    let read = |field| {
        text.lines()
            .find_map(|line| line.strip_prefix(field))
            .and_then(|value| value.split_whitespace().next())
            .and_then(|value| value.parse::<u64>().ok())
            .unwrap_or(0)
            * 1024
    };
    (read("VmRSS:"), read("VmHWM:"))
}

fn checkpoint(path: &Path) -> Option<SolveStatus> {
    read_status(path, "checkpoint")
}

fn read_status(path: &Path, name: &str) -> Option<SolveStatus> {
    SolveStatus::decode(std::fs::read(path.join(name)).ok()?.as_slice()).ok()
}

fn write_status(path: &Path, name: &str, value: &SolveStatus) -> Result<(), Error> {
    let pending = path.join(format!("{name}.new"));
    std::fs::write(&pending, value.encode_to_vec())?;
    std::fs::rename(pending, path.join(name))?;
    Ok(())
}

fn run_job(path: &Path) -> Result<(), Error> {
    let job = SolveJob::decode(std::fs::read(path.join("job"))?.as_slice())?;
    let settings = job.settings.ok_or("missing settings")?;
    #[cfg(target_os = "linux")]
    {
        let limit = libc::rlimit {
            rlim_cur: settings.memory_bytes as libc::rlim_t,
            rlim_max: settings.memory_bytes as libc::rlim_t,
        };
        // The job subprocess owns this limit and exits before another job starts.
        if unsafe { libc::setrlimit(libc::RLIMIT_AS, &limit) } != 0 {
            return Err(std::io::Error::last_os_error().into());
        }
    }
    let source = SolverSnapshot::decode(Snapshot { root: None, leaves: job.prepared })?;
    let start = source.schedule()?;
    let movable: BTreeSet<_> = job.movable.iter().map(String::as_str).collect();
    let rooms: BTreeSet<_> = job.allowed_rooms.iter().map(String::as_str).collect();
    let mut restricted = RestrictedRooms::new();
    let mut pins = PlacementPins::new();
    for (index, section) in source.input.sections.iter().enumerate() {
        let placement = &start.placements[index];
        if !movable.contains(section.name.as_str())
            || (!section.rooms.is_empty()
                && !section.rooms.iter().any(|option| rooms.contains(source.input.rooms[option.room].name.as_str())))
        {
            pins.insert(index, (placement.time_slot, placement.room));
        }
        for option in &section.rooms {
            if !rooms.contains(source.input.rooms[option.room].name.as_str()) {
                restricted
                    .insert((index, option.room), placement.time_slot.filter(|_| placement.room == Some(option.room)));
            }
        }
    }
    for (index, partner) in source.input.partners.iter().enumerate() {
        if let Some(p) = partner
            && pins.contains_key(&p.other)
        {
            let placement = &start.placements[index];
            pins.insert(index, (placement.time_slot, placement.room));
        }
    }
    let personal = if let Some(name) = &job.personal_faculty {
        let faculty = source
            .input
            .faculty
            .iter()
            .position(|faculty| &faculty.name == name)
            .ok_or("unknown personal score owner")?;
        let mut source = source;
        let mut prior = std::mem::replace(
            &mut source.assignments,
            job.personal_baseline.into_iter().map(|value| (value.section.clone(), value)).collect(),
        );
        let invalid = std::mem::take(&mut source.invalid_assignments);
        let baseline = source.schedule()?;
        std::mem::swap(&mut prior, &mut source.assignments);
        source.invalid_assignments = invalid;
        (source, Some((faculty, baseline)))
    } else {
        (source, None)
    };
    let (mut source, personal) = personal;
    source.input.restricted_rooms = restricted.clone();
    let acceptable = |candidate: &Schedule| -> bool {
        let counts = candidate.score.levels.iter().map(|&count| i32::from(count));
        !candidate
            .penalties
            .iter()
            .flatten()
            .any(|penalty| matches!(penalty, crate::score::Penalty::AntiConflict { priority: 0, .. }))
            && counts.take(job.protected_score.len()).cmp(job.protected_score.iter().copied()).is_le()
            && personal
                .as_ref()
                .is_none_or(|(faculty, baseline)| check_personal_placement(baseline, candidate, *faculty).is_ok())
    };
    let stop = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&stop);
    let stop_file = path.join("stop");
    std::thread::spawn(move || {
        while !stop_file.exists() {
            std::thread::sleep(Duration::from_millis(50));
        }
        flag.store(true, Ordering::Relaxed);
    });
    let mut report = SolveStatus { phase: settings.engine.clone(), ..Default::default() };
    let mut best = None;
    let mut save = |candidate: &Schedule, report: &mut SolveStatus| -> crate::error::Result<()> {
        if best.is_none_or(|score| candidate.score < score) && acceptable(candidate) {
            best = Some(candidate.score);
            report.best_score = candidate.score.levels.iter().map(|&count| i32::from(count)).collect();
            let edits = source
                .input
                .sections
                .iter()
                .zip(start.placements.iter().zip(&candidate.placements))
                .filter(|(section, (before, after))| {
                    movable.contains(section.name.as_str())
                        && (before.time_slot, before.room) != (after.time_slot, after.room)
                })
                .map(|(section, (_, after))| ProposedPlacement {
                    section: section.name.clone(),
                    slot: after.time_slot.map(|slot| source.input.time_slots[slot].name.clone()),
                    room: after.room.map(|room| source.input.rooms[room].name.clone()),
                })
                .collect();
            report.candidate = Some(SolvePreview { edits, ..Default::default() });
            write_status(path, "checkpoint", report).map_err(|error| error.to_string())?;
        }
        Ok(())
    };
    let result = match settings.engine.as_str() {
        "sat" => {
            let mut config = SatOpts {
                stop_after_priority: settings.stop_after_priority.map(|priority| priority as u8),
                ..Default::default()
            };
            if !settings.minimum_hallpasses.is_empty() {
                config.minimum_hallpasses = MinimumHallpasses::parse(
                    &settings
                        .minimum_hallpasses
                        .iter()
                        .map(|(level, count)| format!("{level}:{count}"))
                        .collect::<Vec<_>>()
                        .join(","),
                )?;
            }
            let mut filter = |candidate: &Schedule| {
                Ok(acceptable(candidate) && (!settings.improve || candidate.score <= start.score))
            };
            let probe = |probe: SatProbe| {
                let status = SolveStatus {
                    current_priority: Some(probe.priority.into()),
                    probe_hallpasses: Some(probe.hallpasses.into()),
                    sat_variables: probe.variables as u64,
                    sat_clauses: probe.clauses as u64,
                    ..Default::default()
                };
                let _ = write_status(path, "probe", &status);
            };
            let normal = generate_observed_schedule(
                &config,
                &source.input,
                &pins,
                &restricted,
                SatControl { stop: Some(&stop), filter: Some(&mut filter), probe: Some(&probe) },
                |candidate, message| {
                    report.detail = message.into();
                    if let Some(priority) = message.strip_prefix("SAT generated: up to priority level ") {
                        report.completed_priority = priority.parse().ok();
                        report.proven_score_prefix =
                            candidate.optimum_score_prefix.iter().map(|&count| i32::from(count)).collect();
                    }
                    if report.completed_priority.is_some() {
                        save(candidate, &mut report)?;
                    }
                    write_status(path, "checkpoint", &report).map_err(|error| error.to_string().into())
                },
            )
            .map(|_| ());
            if normal.as_ref().is_err_and(|e| e.is::<HardInfeasible>()) && !stop.load(Ordering::Relaxed) {
                report.phase = "coverage".into();
                report.detail = "A complete timetable is impossible. Finding the most meetings that fit.".into();
                write_status(path, "checkpoint", &report)?;
                maximize_coverage(&config, &source.input, &pins, &restricted, &stop, &probe, |schedule, optimal| {
                    if !acceptable(schedule) || (settings.improve && schedule.score > start.score) {
                        if optimal {
                            report.detail =
                                "The maximum-coverage timetable failed the score or improvement checks.".into();
                            if report.candidate.is_none() {
                                report.phase = "rejected".into();
                            }
                            write_status(path, "checkpoint", &report).map_err(|e| e.to_string())?;
                        }
                        return Ok(());
                    }
                    let coverage = diagnose(&source.input, schedule, &pins, optimal);
                    report.detail = format!(
                        "{} of {} meetings placed. {} Curriculum and faculty preferences were not optimized.",
                        coverage.placed,
                        coverage.total,
                        if optimal { "Maximum coverage proven." } else { "Coverage may improve." }
                    );
                    report.coverage = Some(coverage);
                    save(schedule, &mut report)?;
                    // A final unsatisfiable probe can certify the last checkpoint
                    // without changing its assignments or score.
                    write_status(path, "checkpoint", &report).map_err(|e| e.to_string().into())
                })
            } else {
                normal
            }
        }
        "search" | "dfs" => {
            let fixed: Vec<_> = pins.keys().copied().collect();
            let mut schedule = if settings.improve {
                start.clone()
            } else {
                crate::search::warmup_scoped(&source.input, 1, Some(&stop), &fixed, Some(&start))
                    .unwrap_or_else(|| start.clone())
            };
            save(&schedule, &mut report).map_err(|error| error.to_string())?;
            if settings.engine == "search" {
                let config =
                    crate::search_options::GenOpts { dfs_depth: settings.dfs_depth as usize, ..Default::default() };
                crate::search::solve_scoped(
                    &config,
                    &source.input,
                    &mut schedule,
                    u64::from(settings.seconds),
                    Some(stop.clone()),
                    &fixed,
                    |candidate, detail| {
                        if !detail.is_empty() {
                            report.detail = detail.into();
                        }
                        save(candidate, &mut report)
                    },
                );
            } else {
                let mut walk = crate::search::Walk::with_pins(schedule.score, Some(stop.clone()), &fixed);
                let mut iteration = 0;
                while !stop.load(Ordering::Relaxed) {
                    let score = schedule.score;
                    iteration += 1;
                    walk.try_dfs(&source.input, &mut schedule, settings.dfs_depth as usize, false);
                    report.detail = format!("DFS iteration {iteration}");
                    save(&schedule, &mut report).map_err(|error| error.to_string())?;
                    if schedule.score >= score {
                        break;
                    }
                }
            }
            Ok(())
        }
        _ => return Err("unknown solver engine".into()),
    };
    if let Err(error) = result
        && !stop.load(Ordering::Relaxed)
    {
        report.phase = if error.is::<HardInfeasible>() { "infeasible" } else { "failed" }.into();
        report.detail = error.to_string();
        write_status(path, "checkpoint", &report)?;
        return Err(error.to_string().into());
    }
    Ok(())
}
