#![cfg(feature = "server")]

use marmot::server::SchedulingService;
use marmot::sync::wire::{
    Change, CommitRequest, Empty, Record, Term, record::Value, scheduling_client::SchedulingClient,
    scheduling_server::SchedulingServer, snapshot_sync_client::SnapshotSyncClient,
    snapshot_sync_server::SnapshotSyncServer,
};
use tokio::net::TcpListener;
use tokio_stream::wrappers::TcpListenerStream;
use tonic::transport::Server;

#[tokio::test]
async fn seed_term_over_grpc_and_read_matching_snapshot() {
    let directory = tempfile::tempdir().unwrap();
    let database = directory.path().join("term.db");
    let (scheduling, sync) = SchedulingService::open(&database).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(
        Server::builder()
            .add_service(SchedulingServer::new(scheduling))
            .add_service(SnapshotSyncServer::new(sync))
            .serve_with_incoming(TcpListenerStream::new(listener)),
    );
    let mut writer = SchedulingClient::connect(endpoint.clone()).await.unwrap();
    let mut reader = SnapshotSyncClient::connect(endpoint.clone()).await.unwrap();
    let mut roots = reader.watch_root(Empty {}).await.unwrap().into_inner();
    let empty = roots.message().await.unwrap().unwrap();
    let seed = CommitRequest {
        solve_metadata: None,
        score_review: None,
        operation_id: b"seed".to_vec(),
        term: "Fall 2027".into(),
        changes: vec![Change {
            rename: false,
            before: None,
            after: Some(Record { value: Some(Value::Term(Term { name: "Fall 2027".into(), ..Term::default() })) }),
        }],
    };
    let root = writer.commit(seed.clone()).await.unwrap().into_inner();
    assert_ne!(empty, root);
    assert_eq!(roots.message().await.unwrap(), Some(root.clone()));
    assert_eq!(reader.bulk_load(Empty {}).await.unwrap().into_inner().root, Some(root.clone()));
    assert_eq!(writer.commit(seed.clone()).await.unwrap().into_inner(), root);

    let distinct_attempt = CommitRequest { operation_id: b"another seed".to_vec(), ..seed };
    assert_eq!(writer.commit(distinct_attempt).await.unwrap_err().code(), tonic::Code::Aborted);
    #[cfg(feature = "sat")]
    {
        use marmot::sync::wire::{
            AvailabilityWindow, ConflictGroup, Faculty, FacultyAvailability, Section, Slot, SlotTag,
        };
        use prost::Message;

        let values = [
            Value::Slot(Slot { name: "M0900".into(), days: 1, start: 540, duration: 50 }),
            Value::Slot(Slot { name: "M1000".into(), days: 1, start: 600, duration: 50 }),
            Value::SlotTag(SlotTag { name: "morning".into(), slots: vec!["M0900".into(), "M1000".into()] }),
            Value::Faculty(Faculty { name: "Ada".into(), department: "Computing".into(), ..Faculty::default() }),
            Value::Availability(FacultyAvailability {
                blocked_slots: Vec::new(),
                faculty: "Ada".into(),
                windows: vec![AvailabilityWindow { days: 1, start: 540, end: 590 }],
            }),
            Value::Section(Section {
                code: "CS 1010-01".into(),
                department: "Computing".into(),
                course: "CS 1010".into(),
                slot_tags: vec!["morning".into()],
                faculty: vec!["Ada".into()],
                ..Section::default()
            }),
            Value::Section(Section {
                code: "CS 1020-01".into(),
                department: "Computing".into(),
                course: "CS 1020".into(),
                slots: vec!["M0900".into(), "M1000".into()],
                ..Section::default()
            }),
            Value::Section(Section {
                code: "MATH 1010-01".into(),
                department: "Math".into(),
                course: "MATH 1010".into(),
                primary_section: Some("CS 1010-01".into()),
                ..Section::default()
            }),
            Value::Section(Section {
                code: "CS 1030-90".into(),
                department: "Computing".into(),
                course: "CS 1030".into(),
                unscheduled: true,
                ..Section::default()
            }),
            Value::Preferences(marmot::sync::wire::FacultyPreferenceList {
                faculty: "Ada".into(),
                days: 1,
                requests: vec![marmot::sync::wire::FacultyPreference {
                    kind: marmot::sync::wire::PreferenceKind::AvoidTimeSlot as i32,
                    slot: Some("M0900".into()),
                    ..Default::default()
                }],
            }),
            Value::ConflictGroup(ConflictGroup {
                department: "Computing".into(),
                program: "CS".into(),
                name: "required".into(),
                courses: vec!["MATH 1010".into(), "CS 1020".into()],
                ..ConflictGroup::default()
            }),
        ];
        writer
            .commit(CommitRequest {
                solve_metadata: None,
                score_review: None,
                operation_id: b"section".to_vec(),
                term: "Fall 2027".into(),
                changes: values
                    .into_iter()
                    .map(|value| Change { rename: false, before: None, after: Some(Record { value: Some(value) }) })
                    .collect(),
            })
            .await
            .unwrap();

        check_solver_recovery(reader.bulk_load(Empty {}).await.unwrap().into_inner()).await;

        // Exercise the real SAT conversion and first placement over the
        // network. A second result with the same score must be skipped.
        let solved = marmot::remote_solver::solve_sat(endpoint.clone(), b"solve".to_vec()).await.unwrap().unwrap();
        let snapshot = reader.bulk_load(Empty {}).await.unwrap().into_inner();
        assert_eq!(snapshot.root, Some(solved));
        assert!(snapshot.leaves.iter().any(|leaf| matches!(
            Record::decode(leaf.value.as_slice()).unwrap().value,
            Some(Value::SolveMetadata(metadata))
                if metadata.comment.starts_with("SAT generated")
                    && !metadata.optimum_score_prefix.is_empty()
                    && metadata.objective_hash.len() == 32
                    && metadata.assignment_hash.len() == 32
        )));
        assert_eq!(
            snapshot
                .leaves
                .iter()
                .filter(|leaf| {
                    matches!(Record::decode(leaf.value.as_slice()).unwrap().value, Some(Value::Assignment(_)))
                })
                .count(),
            2
        );
        assert!(snapshot.leaves.iter().any(|leaf| {
            leaf.path.as_ref().is_some_and(|path| path.keys.first().is_some_and(|key| key == b"prepared"))
                && matches!(Record::decode(leaf.value.as_slice()).unwrap().value,
                Some(Value::Preferences(list)) if list.requests[0].effective_priority == Some(10))
        }));
        let prepared = snapshot
            .leaves
            .iter()
            .find(|leaf| {
                leaf.path.as_ref().is_some_and(|path| {
                    path.keys.first().is_some_and(|key| key == b"prepared")
                        && path.keys.last().is_some_and(|key| key == b"CS 1010-01")
                })
            })
            .unwrap();
        let Some(Value::Section(section)) = Record::decode(prepared.value.as_slice()).unwrap().value else {
            panic!("expected a prepared section");
        };
        assert_eq!(section.slots, ["M0900"]);
        assert!(snapshot.leaves.iter().any(|leaf| {
            matches!(Record::decode(leaf.value.as_slice()).unwrap().value,
                Some(Value::Assignment(assignment)) if assignment.section == "CS 1020-01" && assignment.slot == "M1000")
        }));
        let editable = snapshot
            .leaves
            .iter()
            .filter_map(|leaf| {
                let path = leaf.path.as_ref()?;
                (path.keys.last()?.as_slice() == b"input").then(|| Record::decode(leaf.value.as_slice()).unwrap())
            })
            .find_map(|record| match record.value {
                Some(Value::Section(section)) if section.code == "CS 1010-01" => Some(section),
                _ => None,
            })
            .unwrap();
        let mut renamed = editable.clone();
        renamed.code = "CS 1010-02".into();
        let rename = CommitRequest {
            solve_metadata: None,
            score_review: None,
            operation_id: b"rename section".to_vec(),
            term: "Fall 2027".into(),
            changes: vec![Change {
                rename: true,
                before: Some(Record { value: Some(Value::Section(editable)) }),
                after: Some(Record { value: Some(Value::Section(renamed)) }),
            }],
        };
        let mut cache = marmot::sync_client::SnapshotCache::load(&mut reader).await.unwrap();
        let changed = writer.commit(rename.clone()).await.unwrap().into_inner();
        assert_eq!(writer.commit(rename).await.unwrap().into_inner(), changed);
        let snapshot = reader.bulk_load(Empty {}).await.unwrap().into_inner();
        assert_eq!(snapshot.root, Some(changed.clone()));
        assert!(snapshot.leaves.iter().any(|leaf| matches!(
            Record::decode(leaf.value.as_slice()).unwrap().value,
            Some(Value::SolveMetadata(metadata)) if metadata.optimum_score_prefix.is_empty()
        )));
        let mut reconnected = SnapshotSyncClient::connect(endpoint.clone()).await.unwrap();
        assert!(cache.reconcile(&mut reconnected).await.unwrap());
        assert_eq!(cache.snapshot().root, Some(changed.clone()));
        assert_eq!(cache.snapshot(), snapshot);
        assert!(
            !cache.snapshot().leaves.iter().any(|leaf| {
                leaf.path.as_ref().is_some_and(|path| path.keys.iter().any(|key| key == b"CS 1010-01"))
            })
        );
        assert!(!cache.reconcile(&mut reconnected).await.unwrap());
        let snapshot_root_before_diagnostics = changed;
        let records: Vec<_> =
            snapshot.leaves.iter().filter_map(|leaf| Record::decode(leaf.value.as_slice()).unwrap().value).collect();
        assert!(records.iter().any(|record| matches!(record,
            Value::Assignment(assignment) if assignment.section == "CS 1010-02"
        )));
        assert!(records.iter().any(|record| matches!(record,
            Value::Section(section) if section.primary_section.as_deref() == Some("CS 1010-02")
        )));
        #[cfg(feature = "cli")]
        {
            use marmot::remote_solver::{Algorithm, solve_interruptible};
            for (operation, algorithm) in [
                (
                    b"search".as_slice(),
                    Algorithm::Search(marmot::search_options::GenOpts {
                        solve_seconds: 1,
                        starting_id: 0,
                        ..Default::default()
                    }),
                ),
                (
                    b"dfs".as_slice(),
                    Algorithm::DepthFirst(marmot::cli::DfsOpts { dfs_depth: 1, repeat: false, ..Default::default() }),
                ),
            ] {
                let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
                assert!(
                    solve_interruptible(endpoint.clone(), operation.to_vec(), stop, algorithm).await.unwrap().is_none()
                );
            }
        }
        assert!(marmot::remote_solver::solve_sat(endpoint, b"solve again".to_vec()).await.unwrap().is_none());
        let availability = records
            .into_iter()
            .find_map(|record| match record {
                Value::Availability(value) => Some(value),
                _ => None,
            })
            .unwrap();
        let mut unavailable = availability.clone();
        unavailable.windows.clear();
        let update = |operation: &[u8], before, after| CommitRequest {
            solve_metadata: None,
            score_review: None,
            operation_id: operation.to_vec(),
            term: "Fall 2027".into(),
            changes: vec![Change {
                rename: false,
                before: Some(Record { value: Some(Value::Availability(before)) }),
                after: Some(Record { value: Some(Value::Availability(after)) }),
            }],
        };
        writer.commit(update(b"remove availability", availability.clone(), unavailable.clone())).await.unwrap();
        let snapshot = reader.bulk_load(Empty {}).await.unwrap().into_inner();
        let score = snapshot
            .leaves
            .iter()
            .find_map(|leaf| match Record::decode(leaf.value.as_slice()).unwrap().value {
                Some(Value::PlacementScore(score)) => Some(score),
                _ => None,
            })
            .unwrap();
        assert_eq!(score.levels[0], 1);
        assert_eq!(score.unplaced, ["CS 1010-02"]);
        let mut issue_codes: Vec<_> = snapshot
            .leaves
            .iter()
            .filter_map(|leaf| match Record::decode(leaf.value.as_slice()).unwrap().value {
                Some(Value::Diagnostic(issue)) if issue.section == "CS 1010-02" => Some(issue.code),
                _ => None,
            })
            .collect();
        issue_codes.sort();
        assert_eq!(issue_codes, ["empty_time_domain", "invalid_assignment"]);

        // The old assignment is retained as the repair before-value.
        assert!(snapshot.leaves.iter().any(|leaf| matches!(
            Record::decode(leaf.value.as_slice()).unwrap().value,
            Some(Value::Assignment(assignment)) if assignment.section == "CS 1010-02"
        )));
        let repaired =
            writer.commit(update(b"restore availability", unavailable, availability)).await.unwrap().into_inner();
        assert_eq!(repaired, snapshot_root_before_diagnostics);
    }
    let before_restart = reader.get_root(Empty {}).await.unwrap().into_inner();
    server.abort();
    let _ = server.await;
    let (scheduling, sync) = SchedulingService::open(&database).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    let restarted = tokio::spawn(
        Server::builder()
            .add_service(SchedulingServer::new(scheduling))
            .add_service(SnapshotSyncServer::new(sync))
            .serve_with_incoming(TcpListenerStream::new(listener)),
    );
    let mut reader = SnapshotSyncClient::connect(endpoint).await.unwrap();
    let cache = marmot::sync_client::SnapshotCache::load(&mut reader).await.unwrap();
    assert_eq!(cache.snapshot().root, Some(before_restart));
    restarted.abort();
}

#[cfg(feature = "sat")]
async fn check_solver_recovery(snapshot: marmot::sync::wire::Snapshot) {
    use marmot::sync::wire::{Root, SolverRecovery, scheduling_server::Scheduling};
    use prost::Message;
    use tonic::{Request, Response, Status};

    struct Reject;
    #[tonic::async_trait]
    impl Scheduling for Reject {
        async fn commit(&self, _: Request<CommitRequest>) -> Result<Response<Root>, Status> {
            Err(Status::aborted("fixture rejected candidate"))
        }
    }

    let published = marmot::sync::Published::new(snapshot.leaves).unwrap();
    let (_publisher, sync) = marmot::sync::SyncService::new(published);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(
        Server::builder()
            .add_service(SchedulingServer::new(Reject))
            .add_service(SnapshotSyncServer::new(sync))
            .serve_with_incoming(TcpListenerStream::new(listener)),
    );
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().to_owned();
    let output = tokio::task::spawn_blocking(move || {
        std::process::Command::new(env!("CARGO_BIN_EXE_marmot-solve")).arg(endpoint).current_dir(path).output().unwrap()
    })
    .await
    .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("Recovery candidate"));
    let files: Vec<_> = std::fs::read_dir(directory.path()).unwrap().collect::<Result<_, _>>().unwrap();
    assert_eq!(files.len(), 1);
    let artifact = std::fs::read(files[0].path()).unwrap();
    let recovery = SolverRecovery::decode(artifact.as_slice()).unwrap();
    assert!(!recovery.outcome_unknown);
    assert_eq!(recovery.candidate.len(), 2);
    let request = recovery.request.unwrap();
    assert_eq!(request.term, "Fall 2027");
    assert!(request.changes.iter().all(|change| change.before.is_none()));
    server.abort();
}

#[tokio::test]
async fn placement_commits_conflict_on_values_and_validate_the_final_room_state() {
    use marmot::sync::wire::{Assignment, Placement, Room, Section, Slot};

    let (scheduling, sync) = SchedulingService::open(std::path::Path::new(":memory:")).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(
        Server::builder()
            .add_service(SchedulingServer::new(scheduling))
            .add_service(SnapshotSyncServer::new(sync))
            .serve_with_incoming(TcpListenerStream::new(listener)),
    );
    let mut first = SchedulingClient::connect(endpoint.clone()).await.unwrap();
    let mut second = SchedulingClient::connect(endpoint.clone()).await.unwrap();
    let mut reader = SnapshotSyncClient::connect(endpoint).await.unwrap();
    let request = |operation: &str, changes| CommitRequest {
        solve_metadata: None,
        score_review: None,
        operation_id: operation.as_bytes().to_vec(),
        term: "Fall 2027".into(),
        changes,
    };
    let edit = |before: Option<Value>, after: Option<Value>| Change {
        before: before.map(|value| Record { value: Some(value) }),
        after: after.map(|value| Record { value: Some(value) }),
        rename: false,
    };
    let mut seed = vec![
        Value::Term(Term { name: "Fall 2027".into(), ..Term::default() }),
        Value::Slot(Slot { name: "M0900".into(), start: 540, duration: 50, days: 1 }),
    ];
    for room in ["A", "B", "C"] {
        seed.push(Value::Room(Room { name: room.into(), ..Room::default() }));
    }
    for section in ["CS 1010-01", "CS 1010-02", "CS 1010-03"] {
        seed.push(Value::Section(Section {
            code: section.into(),
            course: "CS 1010".into(),
            department: "Computing".into(),
            rooms: ["A", "B", "C"].map(str::to_owned).to_vec(),
            slots: vec!["M0900".into()],
            requires_room: true,
            ..Section::default()
        }));
    }
    first.commit(request("seed", seed.into_iter().map(|record| edit(None, Some(record))).collect())).await.unwrap();

    let assign = |section: &str, room: &str| {
        Value::Assignment(Assignment { section: section.into(), slot: "M0900".into(), room: Some(room.into()) })
    };
    let a = "CS 1010-01";
    let b = "CS 1010-02";
    let c = "CS 1010-03";
    let before_placement = reader.bulk_load(Empty {}).await.unwrap().into_inner();
    assert!(
        !before_placement
            .leaves
            .iter()
            .any(|leaf| { leaf.path.as_ref().is_some_and(|path| path.keys == [b"placement_present".to_vec()]) })
    );
    let initial = || vec![edit(None, Some(Value::Placement(Placement {}))), edit(None, Some(assign(a, "A")))];
    let first_request = request("initial placement one", initial());
    let second_request = request("initial placement two", initial());
    let (result_one, result_two) =
        tokio::join!(first.commit(first_request.clone()), second.commit(second_request.clone()),);
    let (winner, loser, winning_request) = match (result_one, result_two) {
        (Ok(winner), Err(loser)) => (winner, loser, first_request),
        (Err(loser), Ok(winner)) => (winner, loser, second_request),
        _ => panic!("exactly one first placement must commit"),
    };
    assert_eq!(loser.code(), tonic::Code::Aborted);
    let partial = reader.bulk_load(Empty {}).await.unwrap().into_inner();
    assert_eq!(partial.root, Some(winner.into_inner()));
    use prost::Message;
    let score = partial
        .leaves
        .iter()
        .find_map(|leaf| match Record::decode(leaf.value.as_slice()).unwrap().value {
            Some(Value::PlacementScore(score)) => Some(score),
            _ => None,
        })
        .unwrap();
    assert_eq!(score.levels[0], 2);
    assert_eq!(score.unplaced, [b, c]);
    assert_eq!(first.commit(winning_request).await.unwrap().into_inner(), partial.root.unwrap());

    let accepted =
        second.commit(request("disjoint addition", vec![edit(None, Some(assign(b, "B")))])).await.unwrap().into_inner();

    // Before-values on c still match. Occupancy validation rejects its
    // claim on B and leaves the previously accepted snapshot unchanged.
    let collision = first.commit(request("occupied", vec![edit(None, Some(assign(c, "B")))])).await.unwrap_err();
    assert_eq!(collision.code(), tonic::Code::InvalidArgument);
    assert_eq!(reader.get_root(Empty {}).await.unwrap().into_inner(), accepted);

    let swapped = first
        .commit(request(
            "swap",
            vec![edit(Some(assign(a, "A")), Some(assign(a, "B"))), edit(Some(assign(b, "B")), Some(assign(b, "A")))],
        ))
        .await
        .unwrap()
        .into_inner();
    let stale = second
        .commit(request("stale", vec![edit(None, Some(assign(c, "C"))), edit(Some(assign(b, "B")), None)]))
        .await
        .unwrap_err();
    assert_eq!(stale.code(), tonic::Code::Aborted);
    assert_eq!(reader.get_root(Empty {}).await.unwrap().into_inner(), swapped);
    // Match the reviewed delta against committed state under the writer.
    let mut reviewed = request("reviewed placement", vec![edit(None, Some(assign(c, "C")))]);
    let mut expected_delta = vec![0; marmot::score::PRIORITY_LEVELS];
    reviewed.score_review = Some(marmot::sync::wire::ScoreReview { expected_delta: expected_delta.clone() });
    let mismatch = first.commit(reviewed.clone()).await.unwrap_err();
    assert_eq!(mismatch.code(), tonic::Code::Aborted);
    assert!(mismatch.message().contains("expected 0, actual -1"));
    assert_eq!(reader.get_root(Empty {}).await.unwrap().into_inner(), swapped);

    expected_delta[0] = -1;
    reviewed.score_review.as_mut().unwrap().expected_delta = expected_delta;
    let saved = first.commit(reviewed.clone()).await.unwrap().into_inner();
    assert_eq!(second.commit(reviewed).await.unwrap().into_inner(), saved);

    let mut removal = request("reviewed removal", vec![edit(Some(assign(c, "C")), None)]);
    let mut expected_delta = vec![0; marmot::score::PRIORITY_LEVELS];
    expected_delta[0] = 1;
    removal.score_review = Some(marmot::sync::wire::ScoreReview { expected_delta });
    removal.solve_metadata = Some(marmot::sync::wire::SolveMetadata::default());
    let removed = first.commit(removal).await.unwrap().into_inner();
    assert_eq!(reader.get_root(Empty {}).await.unwrap().into_inner(), removed);
    server.abort();
}
