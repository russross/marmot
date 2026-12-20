#![cfg(feature = "server")]

use marmot::authorization::{Action, GrantBook, record_key};
use marmot::score::PRIORITY_LEVELS;
use marmot::server::SchedulingService;
use marmot::sync::wire::{
    Change, CommitRequest, CustomPolicy, Empty, Meeting, PolicyGroup, PolicyRole, PolicyRoleAssignment, Record,
    RoleConfiguration, ScoreReview, SectionMeeting, Term, record::Value, scheduling_client::SchedulingClient,
    scheduling_server::SchedulingServer, snapshot_sync_client::SnapshotSyncClient,
    snapshot_sync_server::SnapshotSyncServer,
};
use marmot::transactions::preview_commit;
#[cfg(feature = "worker")]
use marmot::wire::{ProposedPlacement, Snapshot, SolveJob, SolveSettings, SolveStatus};
use prost::Message;
#[cfg(feature = "worker")]
use std::{fs, process::Command};
use tokio::net::TcpListener;
use tokio_stream::wrappers::TcpListenerStream;
use tonic::transport::Server;

fn membership(code: &str) -> Value {
    Value::SectionMeeting(SectionMeeting {
        code: format!("{code}.1"),
        meeting: format!("{code}.1"),
        ..Default::default()
    })
}

fn bootstrap(service: &SchedulingService) {
    service.bootstrap(Term { name: "Fall 2027".into(), ..Default::default() }, "Admin", "initial").unwrap();
}

async fn writer(
    endpoint: &str,
) -> SchedulingClient<
    tonic::service::interceptor::InterceptedService<
        tonic::transport::Channel,
        impl tonic::service::Interceptor + Clone + use<>,
    >,
> {
    use marmot::sync::wire::{LoginRequest, accounts_client::AccountsClient};
    use tonic::metadata::MetadataValue;

    let channel = tonic::transport::Endpoint::from_shared(endpoint.to_owned()).unwrap().connect().await.unwrap();
    let token = AccountsClient::new(channel.clone())
        .login(LoginRequest { account: "Admin".into(), password: "initial".into() })
        .await
        .unwrap()
        .into_inner()
        .token;
    SchedulingClient::with_interceptor(channel, move |mut request: tonic::Request<()>| {
        request.metadata_mut().insert_bin("marmot-session-bin", MetadataValue::from_bytes(&token));
        request.metadata_mut().insert("marmot-acting-role", MetadataValue::from_static("college-admin"));
        Ok(request)
    })
}

#[tokio::test]
async fn seed_term_over_grpc_and_read_matching_snapshot() {
    let directory = tempfile::tempdir().unwrap();
    let database = directory.path().join("term.db");
    let (scheduling, sync) = SchedulingService::open(&database).unwrap();
    bootstrap(&scheduling);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(
        Server::builder()
            .add_service(marmot::sync::wire::accounts_server::AccountsServer::new(scheduling.clone()))
            .add_service(SchedulingServer::new(scheduling))
            .add_service(SnapshotSyncServer::new(sync))
            .serve_with_incoming(TcpListenerStream::new(listener)),
    );
    let mut writer = writer(&endpoint).await;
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
            after: Some(Record {
                value: Some(Value::Department(marmot::sync::wire::Department { name: "Computing".into() })),
            }),
        }],
    };
    let mut anonymous = SchedulingClient::connect(endpoint.clone()).await.unwrap();
    assert_eq!(anonymous.commit(seed.clone()).await.unwrap_err().code(), tonic::Code::Unauthenticated);
    let root = writer.commit(seed.clone()).await.unwrap().into_inner();
    assert_ne!(empty, root);
    assert_eq!(roots.message().await.unwrap(), Some(root.clone()));
    assert_eq!(reader.bulk_load(Empty {}).await.unwrap().into_inner().root, Some(root.clone()));
    assert_eq!(writer.commit(seed.clone()).await.unwrap().into_inner(), root);

    let distinct_attempt = CommitRequest { operation_id: b"another seed".to_vec(), ..seed };
    assert_eq!(writer.commit(distinct_attempt).await.unwrap_err().code(), tonic::Code::Aborted);
    {
        use marmot::sync::wire::{
            AvailabilityWindow, ConflictGroup, Faculty, FacultyAvailability, Section, Slot, SlotTag,
        };

        let values = [
            Value::Department(marmot::wire::Department { name: "Math".into() }),
            Value::Course(marmot::wire::Course {
                code: "CS 1010".into(),
                department: "Computing".into(),
                ..Default::default()
            }),
            Value::Course(marmot::wire::Course {
                code: "CS 1020".into(),
                department: "Computing".into(),
                ..Default::default()
            }),
            Value::Course(marmot::wire::Course {
                code: "CS 1030".into(),
                department: "Computing".into(),
                ..Default::default()
            }),
            Value::Course(marmot::wire::Course {
                code: "MATH 1010".into(),
                department: "Math".into(),
                ..Default::default()
            }),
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
                faculty: vec!["Ada".into()],
                code: "CS 1010-01".into(),
                course: "CS 1010".into(),
                ..Default::default()
            }),
            membership("CS 1010-01"),
            Value::Meeting(Meeting {
                cross_listed: true,
                manager: Some("Computing".into()),
                code: "CS 1010-01.1".into(),
                slot_tags: vec!["morning".into()],
                ..Meeting::default()
            }),
            Value::Section(Section { code: "CS 1020-01".into(), course: "CS 1020".into(), ..Default::default() }),
            membership("CS 1020-01"),
            Value::Meeting(Meeting {
                code: "CS 1020-01.1".into(),
                slots: vec!["M0900".into(), "M1000".into()],
                ..Meeting::default()
            }),
            Value::Section(Section { code: "MATH 1010-01".into(), course: "MATH 1010".into(), ..Section::default() }),
            Value::SectionMeeting(marmot::wire::SectionMeeting {
                code: "MATH 1010-01.1".into(),
                meeting: "CS 1010-01.1".into(),
                reason: "Cross-listing".into(),
                ..Default::default()
            }),
            Value::Section(Section {
                code: "CS 1030-90".into(),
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
            Value::Program(marmot::wire::Program { name: "CS".into(), department: "Computing".into() }),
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

        let mut changes = vec![Change {
            before: None,
            after: Some(Record { value: Some(Value::Placement(marmot::wire::Placement {})) }),
            rename: false,
        }];
        changes.extend([("CS 1010-01.1", "M0900"), ("CS 1020-01.1", "M1000")].into_iter().map(|(section, slot)| {
            Change {
                before: None,
                after: Some(Record {
                    value: Some(Value::Assignment(marmot::wire::Assignment {
                        section: section.into(),
                        slot: slot.into(),
                        room: None,
                    })),
                }),
                rename: false,
            }
        }));
        let cache = marmot::sync_client::SnapshotCache::load(&mut reader).await.unwrap();
        let mut request = CommitRequest {
            operation_id: b"reviewed first solve".to_vec(),
            term: "Fall 2027".into(),
            changes,
            solve_metadata: None,
            score_review: None,
        };
        request.score_review = preview_commit(&cache.snapshot(), &request, "Admin", true).unwrap();
        writer.commit(request).await.unwrap();
        let snapshot = reader.bulk_load(Empty {}).await.unwrap().into_inner();
        let paths: Vec<_> = snapshot.leaves.iter().map(|leaf| &leaf.path.as_ref().unwrap().keys).collect();
        assert!(paths.iter().all(|path| (1..=2).contains(&path.len())));
        assert!(paths.iter().any(|path| path.as_slice() == [b"section".as_slice(), b"CS 1010-01"]));
        for kind in ["meeting", "section_meeting", "prepared_meeting", "assignment"] {
            assert!(paths.iter().any(|path| path.as_slice() == [kind.as_bytes(), b"CS 1010-01.1"]));
        }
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
            leaf.path.as_ref().is_some_and(|path| path.keys.first().is_some_and(|key| key == b"prepared_preferences"))
                && matches!(Record::decode(leaf.value.as_slice()).unwrap().value,
                Some(Value::Preferences(list)) if list.requests[0].effective_priority == Some(10))
        }));
        let prepared = snapshot
            .leaves
            .iter()
            .find(|leaf| {
                leaf.path.as_ref().is_some_and(|path| {
                    path.keys.first().is_some_and(|key| key == b"prepared_meeting")
                        && path.keys.last().is_some_and(|key| key == b"CS 1010-01.1")
                })
            })
            .unwrap();
        let Some(Value::PreparedMeeting(section)) = Record::decode(prepared.value.as_slice()).unwrap().value else {
            panic!("expected a prepared section");
        };
        assert_eq!(section.slots, ["M0900"]);
        assert!(snapshot.leaves.iter().any(|leaf| {
            matches!(Record::decode(leaf.value.as_slice()).unwrap().value,
                Some(Value::Assignment(assignment)) if assignment.section == "CS 1020-01.1" && assignment.slot == "M1000")
        }));
        let editable = snapshot
            .leaves
            .iter()
            .filter_map(|leaf| {
                let path = leaf.path.as_ref()?;
                (path.keys.first()?.as_slice() == b"section").then(|| Record::decode(leaf.value.as_slice()).unwrap())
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
            Value::Assignment(assignment) if assignment.section == "CS 1010-02.1"
        )));
        assert!(records.iter().any(|record| matches!(record,
            Value::SectionMeeting(link) if link.code=="MATH 1010-01.1" && link.meeting=="CS 1010-02.1"
        )));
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
        assert_eq!(score.unplaced, ["CS 1010-02.1"]);
        let mut issue_codes: Vec<_> = snapshot
            .leaves
            .iter()
            .filter_map(|leaf| match Record::decode(leaf.value.as_slice()).unwrap().value {
                Some(Value::Diagnostic(issue)) if issue.section == "CS 1010-02.1" => Some(issue.code),
                _ => None,
            })
            .collect();
        issue_codes.sort();
        assert_eq!(issue_codes, ["empty_time_domain", "invalid_assignment"]);

        // The old assignment is retained as the repair before-value.
        assert!(snapshot.leaves.iter().any(|leaf| matches!(
            Record::decode(leaf.value.as_slice()).unwrap().value,
            Some(Value::Assignment(assignment)) if assignment.section == "CS 1010-02.1"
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
            .add_service(marmot::sync::wire::accounts_server::AccountsServer::new(scheduling.clone()))
            .add_service(SchedulingServer::new(scheduling))
            .add_service(SnapshotSyncServer::new(sync))
            .serve_with_incoming(TcpListenerStream::new(listener)),
    );
    let mut reader = SnapshotSyncClient::connect(endpoint).await.unwrap();
    let cache = marmot::sync_client::SnapshotCache::load(&mut reader).await.unwrap();
    assert_eq!(cache.snapshot().root, Some(before_restart));
    restarted.abort();
}

#[tokio::test]
async fn placement_commits_conflict_on_values_and_validate_the_final_room_state() {
    use marmot::sync::wire::{Assignment, Placement, Room, Section, Slot};

    let (scheduling, sync) = SchedulingService::open(std::path::Path::new(":memory:")).unwrap();
    bootstrap(&scheduling);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(
        Server::builder()
            .add_service(marmot::sync::wire::accounts_server::AccountsServer::new(scheduling.clone()))
            .add_service(SchedulingServer::new(scheduling))
            .add_service(SnapshotSyncServer::new(sync))
            .serve_with_incoming(TcpListenerStream::new(listener)),
    );
    let mut first = writer(&endpoint).await;
    let mut second = writer(&endpoint).await;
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
    let mut seed = vec![Value::Slot(Slot { name: "M0900".into(), start: 540, duration: 50, days: 1 })];
    seed.extend([
        Value::Program(marmot::wire::Program { name: "BS".into(), department: "Computing".into() }),
        Value::Department(marmot::wire::Department { name: "Computing".into() }),
        Value::Course(marmot::wire::Course {
            code: "CS 1010".into(),
            department: "Computing".into(),
            ..Default::default()
        }),
    ]);
    for room in ["A", "B", "C"] {
        seed.push(Value::Room(Room { name: room.into(), ..Room::default() }));
    }
    for section in ["CS 1010-01", "CS 1010-02", "CS 1010-03"] {
        seed.push(Value::Section(Section { code: section.into(), course: "CS 1010".into(), ..Default::default() }));
        seed.push(membership(section));
        seed.push(Value::Meeting(Meeting {
            code: format!("{section}.1"),
            rooms: ["A", "B", "C"].map(str::to_owned).to_vec(),
            slots: vec!["M0900".into()],
            requires_room: true,
            ..Meeting::default()
        }));
    }
    first.commit(request("seed", seed.into_iter().map(|record| edit(None, Some(record))).collect())).await.unwrap();

    let assign = |section: &str, room: &str| {
        Value::Assignment(Assignment { section: section.into(), slot: "M0900".into(), room: Some(room.into()) })
    };
    let a = "CS 1010-01.1";
    let b = "CS 1010-02.1";
    let c = "CS 1010-03.1";
    let before_placement = reader.bulk_load(Empty {}).await.unwrap().into_inner();
    assert!(
        !before_placement
            .leaves
            .iter()
            .any(|leaf| { leaf.path.as_ref().is_some_and(|path| path.keys == [b"placement".to_vec()]) })
    );
    let initial = || vec![edit(None, Some(Value::Placement(Placement {}))), edit(None, Some(assign(a, "A")))];
    // Invalid requests cannot claim the operation ID or create a partial placement.
    for length in [PRIORITY_LEVELS - 1, PRIORITY_LEVELS + 1] {
        let mut malformed = request("initial placement one", initial());
        malformed.score_review = Some(ScoreReview { expected_delta: vec![0; length], eligibility_digest: None });
        let error = first.commit(malformed).await.unwrap_err();
        assert_eq!(error.code(), tonic::Code::InvalidArgument);
        assert!(error.message().contains("one count per priority"));
    }
    let mut duplicate = initial();
    duplicate.push(edit(None, Some(assign(a, "B"))));
    let error = first.commit(request("initial placement one", duplicate)).await.unwrap_err();
    assert_eq!(error.code(), tonic::Code::InvalidArgument);
    assert!(error.message().contains("duplicate change key"));
    assert_eq!(reader.bulk_load(Empty {}).await.unwrap().into_inner(), before_placement);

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
    #[cfg(feature = "worker")]
    verify_worker_checkpoint(&partial);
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
    assert_eq!(first.commit(winning_request.clone()).await.unwrap().into_inner(), partial.root.clone().unwrap());

    let accepted =
        second.commit(request("disjoint addition", vec![edit(None, Some(assign(b, "B")))])).await.unwrap().into_inner();

    // An exact retry after another commit returns the original receipt without republishing it.
    assert_eq!(first.commit(winning_request).await.unwrap().into_inner(), partial.root.unwrap());
    assert_eq!(reader.get_root(Empty {}).await.unwrap().into_inner(), accepted);

    // Before-values on c still match. Occupancy validation rejects its
    // claim on B and leaves the previously accepted snapshot unchanged.
    let collision = first.commit(request("occupied", vec![edit(None, Some(assign(c, "B")))])).await.unwrap_err();
    assert_eq!(collision.code(), tonic::Code::InvalidArgument);
    assert_eq!(reader.get_root(Empty {}).await.unwrap().into_inner(), accepted);

    let swap = request(
        "swap",
        vec![edit(Some(assign(a, "A")), Some(assign(a, "B"))), edit(Some(assign(b, "B")), Some(assign(b, "A")))],
    );
    let mut again = request("swap again", swap.changes.clone());
    let snapshot = reader.bulk_load(Empty {}).await.unwrap().into_inner();
    again.score_review = preview_commit(&snapshot, &again, "Admin", true).unwrap();
    assert!(again.score_review.as_ref().unwrap().eligibility_digest.is_some());
    let swapped = first.commit(swap).await.unwrap().into_inner();
    // A previously reviewed swap remains valid after the values change away and back.
    let reverse = request(
        "reverse",
        vec![edit(Some(assign(a, "B")), Some(assign(a, "A"))), edit(Some(assign(b, "A")), Some(assign(b, "B")))],
    );
    assert_eq!(first.commit(reverse).await.unwrap().into_inner(), accepted);
    assert_eq!(second.commit(again).await.unwrap().into_inner(), swapped);
    let stale = second
        .commit(request("stale", vec![edit(None, Some(assign(c, "C"))), edit(Some(assign(b, "B")), None)]))
        .await
        .unwrap_err();
    assert_eq!(stale.code(), tonic::Code::Aborted);
    assert_eq!(reader.get_root(Empty {}).await.unwrap().into_inner(), swapped);
    // Match the reviewed delta against committed state under the writer.
    let mut reviewed = request("reviewed placement", vec![edit(None, Some(assign(c, "C")))]);
    let mut expected_delta = vec![0; PRIORITY_LEVELS];
    reviewed.score_review = Some(ScoreReview { expected_delta: expected_delta.clone(), eligibility_digest: None });
    let mismatch = first.commit(reviewed.clone()).await.unwrap_err();
    assert_eq!(mismatch.code(), tonic::Code::Aborted);
    assert!(mismatch.message().contains("expected 0, actual -1"));
    assert_eq!(reader.get_root(Empty {}).await.unwrap().into_inner(), swapped);

    expected_delta[0] = -1;
    reviewed.score_review.as_mut().unwrap().expected_delta = expected_delta;
    let cache = marmot::sync_client::SnapshotCache::load(&mut reader).await.unwrap();
    reviewed.score_review = preview_commit(&cache.snapshot(), &reviewed, "Admin", true).unwrap();
    let room_update = |id, name: &str| {
        request(
            id,
            vec![edit(
                Some(Value::Room(Room { name: name.into(), ..Default::default() })),
                Some(Value::Room(Room { name: name.into(), capacity: 25, ..Default::default() })),
            )],
        )
    };
    first.commit(room_update("unrelated capacity", "A")).await.unwrap();
    // Every section initially lists A, B and C. Use an unreferenced building
    // edit to check that a different root need not invalidate the review.
    let rejected = first.commit(reviewed.clone()).await.unwrap_err();
    assert_eq!(rejected.code(), tonic::Code::Aborted);
    assert!(rejected.message().contains("placement eligibility"));
    let cache = marmot::sync_client::SnapshotCache::load(&mut reader).await.unwrap();
    reviewed.score_review.as_mut().unwrap().eligibility_digest = None;
    reviewed.score_review = preview_commit(&cache.snapshot(), &reviewed, "Admin", true).unwrap();
    first
        .commit(request(
            "add satisfied anti-conflict",
            vec![edit(
                None,
                Some(Value::AntiConflict(marmot::wire::AntiConflict {
                    department: "Computing".into(),
                    program: "BS".into(),
                    name: "soft".into(),
                    section: c.into(),
                    sections: vec![b.into()],
                    priority: 1,
                    ..Default::default()
                })),
            )],
        ))
        .await
        .unwrap();
    let rejected = first.commit(reviewed.clone()).await.unwrap_err();
    assert_eq!(rejected.code(), tonic::Code::Aborted);
    assert!(rejected.message().contains("placement eligibility"));
    let cache = marmot::sync_client::SnapshotCache::load(&mut reader).await.unwrap();
    let old_delta = reviewed.score_review.as_mut().unwrap();
    old_delta.eligibility_digest = None;
    reviewed.score_review = preview_commit(&cache.snapshot(), &reviewed, "Admin", true).unwrap();
    first
        .commit(request(
            "unrelated building",
            vec![edit(
                None,
                Some(Value::Building(marmot::wire::Building { name: "Unused Hall".into(), display_name: None })),
            )],
        ))
        .await
        .unwrap();
    let saved = first.commit(reviewed.clone()).await.unwrap().into_inner();
    assert_eq!(second.commit(reviewed).await.unwrap().into_inner(), saved);

    let mut removal = request("reviewed removal", vec![edit(Some(assign(c, "C")), None)]);
    let mut expected_delta = vec![0; PRIORITY_LEVELS];
    expected_delta[0] = 1;
    removal.score_review = Some(ScoreReview { expected_delta, eligibility_digest: None });
    removal.solve_metadata = Some(marmot::sync::wire::SolveMetadata::default());
    let removed = first.commit(removal).await.unwrap().into_inner();
    assert_eq!(reader.get_root(Empty {}).await.unwrap().into_inner(), removed);
    let mut cache = marmot::sync_client::SnapshotCache::load(&mut reader).await.unwrap();
    let later = Value::Assignment(Assignment { section: b.into(), slot: "M1000".into(), room: Some("A".into()) });
    let meeting = |slots: Vec<String>| {
        Value::Meeting(Meeting {
            code: b.into(),
            rooms: ["A", "B", "C"].map(str::to_owned).to_vec(),
            slots,
            requires_room: true,
            ..Meeting::default()
        })
    };
    first
        .commit(request(
            "move target to later slot",
            vec![
                edit(None, Some(Value::Slot(Slot { name: "M1000".into(), start: 600, duration: 50, days: 1 }))),
                edit(Some(meeting(vec!["M0900".into()])), Some(meeting(vec!["M0900".into(), "M1000".into()]))),
                edit(Some(assign(b, "A")), Some(later.clone())),
            ],
        ))
        .await
        .unwrap();
    let anti_conflict = Value::AntiConflict(marmot::wire::AntiConflict {
        department: "Computing".into(),
        program: "BS".into(),
        name: "hard".into(),
        section: a.into(),
        sections: vec![b.into()],
        priority: 0,
        ..Default::default()
    });
    let result = first
        .commit(request("introduce hard anti-conflict", vec![edit(None, Some(anti_conflict))]))
        .await
        .unwrap()
        .into_inner();
    assert!(cache.reconcile(&mut reader).await.unwrap());
    let snapshot = cache.snapshot();
    assert_eq!(snapshot.root, Some(result));
    let score = snapshot
        .leaves
        .iter()
        .find_map(|leaf| match Record::decode(leaf.value.as_slice()).unwrap().value {
            Some(Value::PlacementScore(score)) => Some(score),
            _ => None,
        })
        .unwrap();
    assert_eq!(score.unplaced, [a, c]);
    assert_eq!(score.levels[0], 2);
    let rejected = first
        .commit(request("explicit invalid assignment", vec![edit(Some(assign(a, "B")), Some(assign(a, "C")))]))
        .await
        .unwrap_err();
    assert_eq!(rejected.code(), tonic::Code::InvalidArgument);
    assert!(rejected.message().contains("hard anti-conflict"));

    // The invalid assignment is still stored. Removing the placement must remove it too.
    let mut delete =
        request("delete placement", vec![edit(Some(Value::Placement(Placement {})), None), edit(Some(later), None)]);
    let error = first.commit(delete.clone()).await.unwrap_err();
    assert_eq!(error.code(), tonic::Code::InvalidArgument);
    assert_eq!(reader.bulk_load(Empty {}).await.unwrap().into_inner(), snapshot);
    delete.changes.push(edit(Some(assign(a, "B")), None));
    let mut delta = vec![0; PRIORITY_LEVELS];
    delta[0] = 1;
    delete.score_review = Some(ScoreReview { expected_delta: delta, eligibility_digest: None });
    first.commit(delete).await.unwrap();
    assert!(cache.reconcile(&mut reader).await.unwrap());
    assert!(cache.snapshot().leaves.iter().all(|leaf| !matches!(
        leaf.path.as_ref().unwrap().keys[0].as_slice(),
        b"assignment" | b"placement" | b"prepared_placement_score" | b"prepared_solve_metadata"
    )));
    server.abort();
}

#[tokio::test]
async fn policy_batches_publish_atomically_and_bound_delegation() {
    use marmot::sync::wire::{
        AntiConflict, AuthorizationState, ConflictGroup, Department, Faculty, LoginRequest, PolicyChange,
        PolicyChangeRequest, PolicyScope, Program, SchedulingClosure, SchedulingGrant, SetPasswordRequest,
        accounts_client::AccountsClient, accounts_server::AccountsServer,
        policy_administration_client::PolicyAdministrationClient,
        policy_administration_server::PolicyAdministrationServer, policy_change, policy_scope,
    };
    use sha2::{Digest, Sha256};
    use tonic::{Code, Request, metadata::MetadataValue};

    let (scheduling, sync) = SchedulingService::open(std::path::Path::new(":memory:")).unwrap();
    bootstrap(&scheduling);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(
        Server::builder()
            .add_service(AccountsServer::new(scheduling.clone()))
            .add_service(PolicyAdministrationServer::new(scheduling.clone()))
            .add_service(SchedulingServer::new(scheduling))
            .add_service(SnapshotSyncServer::new(sync))
            .serve_with_incoming(TcpListenerStream::new(listener)),
    );
    let section = marmot::wire::Section {
        code: "CS 1010-01".into(),
        course: "CS 1010".into(),
        faculty: vec!["Chair".into()],
        ..Default::default()
    };
    let meeting =
        Meeting { code: "CS 1010-01.1".into(), slots: vec!["M0900".into(), "M1000".into()], ..Default::default() };
    let assignment = marmot::wire::Assignment { section: meeting.code.clone(), slot: "M0900".into(), room: None };
    let shared = marmot::wire::RoomTag { name: "Shared".into(), rooms: vec!["Lab".into()] };
    let shared_time = marmot::wire::SlotTag { name: "Shared times".into(), slots: vec!["M0900".into()] };
    let mut writer = writer(&endpoint).await;
    writer
        .commit(CommitRequest {
            operation_id: b"seed policy test".to_vec(),
            term: "Fall 2027".into(),
            changes: [
                Value::Slot(marmot::wire::Slot { name: "M0900".into(), days: 1, start: 540, duration: 50 }),
                Value::Slot(marmot::wire::Slot { name: "M1000".into(), days: 1, start: 600, duration: 50 }),
                Value::Room(marmot::wire::Room {
                    name: "Lab".into(),
                    departments: vec!["Math".into()],
                    ..Default::default()
                }),
                Value::RoomTag(shared.clone()),
                Value::SlotTag(shared_time.clone()),
                Value::Course(marmot::wire::Course {
                    code: "CS 1010".into(),
                    department: "Computing".into(),
                    ..Default::default()
                }),
                Value::Course(marmot::wire::Course {
                    code: "MATH 1010".into(),
                    department: "Math".into(),
                    ..Default::default()
                }),
                Value::Section(section.clone()),
                membership(&section.code),
                Value::Meeting(meeting.clone()),
                Value::Section(marmot::wire::Section {
                    code: "MATH 1010-01".into(),
                    course: "MATH 1010".into(),
                    ..Default::default()
                }),
                membership("MATH 1010-01"),
                Value::Meeting(Meeting {
                    code: "MATH 1010-01.1".into(),
                    manager: Some("Math".into()),
                    requires_room: true,
                    room_tags: vec!["Shared".into()],
                    slot_tags: vec!["Shared times".into()],
                    slots: vec!["M0900".into()],
                    ..Default::default()
                }),
                Value::Placement(marmot::wire::Placement {}),
                Value::Assignment(assignment.clone()),
                Value::Department(Department { name: "Computing".into() }),
                Value::Department(Department { name: "Math".into() }),
                Value::Program(Program { name: "Computing major".into(), department: "Computing".into() }),
                Value::Faculty(Faculty { name: "Chair".into(), department: "Computing".into(), ..Default::default() }),
                Value::Faculty(Faculty { name: "Outside".into(), department: "Math".into(), ..Default::default() }),
            ]
            .into_iter()
            .map(|value| Change { before: None, after: Some(Record { value: Some(value) }), rename: false })
            .collect(),
            ..Default::default()
        })
        .await
        .unwrap();
    let mut accounts = AccountsClient::connect(endpoint.clone()).await.unwrap();
    let admin = accounts
        .login(LoginRequest { account: "Admin".into(), password: "initial".into() })
        .await
        .unwrap()
        .into_inner();
    accounts
        .set_password(SetPasswordRequest {
            token: admin.token.clone(),
            acting_as_college_admin: true,
            account: "Chair".into(),
            password: Some("chair".into()),
        })
        .await
        .unwrap();
    let chair =
        accounts.login(LoginRequest { account: "Chair".into(), password: "chair".into() }).await.unwrap().into_inner();
    let mut reader = SnapshotSyncClient::connect(endpoint.clone()).await.unwrap();
    let mut policy = PolicyAdministrationClient::connect(endpoint.clone()).await.unwrap();
    async fn current(reader: &mut SnapshotSyncClient<tonic::transport::Channel>) -> AuthorizationState {
        reader
            .bulk_load(Empty {})
            .await
            .unwrap()
            .into_inner()
            .leaves
            .into_iter()
            .find_map(|leaf| match Record::decode(leaf.value.as_slice()).unwrap().value {
                Some(Value::Authorization(state)) => Some(state),
                _ => None,
            })
            .unwrap()
    }
    let request =
        |state: &AuthorizationState, operation: &str, edits: Vec<policy_change::Change>| PolicyChangeRequest {
            operation_id: operation.as_bytes().to_vec(),
            term: "Fall 2027".into(),
            expected_policy_hash: Sha256::digest(state.encode_to_vec()).to_vec(),
            expected_result_hash: None,
            changes: edits.into_iter().map(|change| PolicyChange { change: Some(change) }).collect(),
        };
    let authenticate = |body, token: &[u8], college_admin| {
        let mut request = Request::new(body);
        request.metadata_mut().insert_bin("marmot-session-bin", MetadataValue::from_bytes(token));
        if college_admin {
            request.metadata_mut().insert("marmot-acting-role", MetadataValue::from_static("college-admin"));
        }
        request
    };
    let grant = |name: &str, action: &str| {
        policy_change::Change::IssueGrant(SchedulingGrant {
            name: name.into(),
            grantee: "Chair".into(),
            action: action.into(),
            delegable: true,
            scope: Some(PolicyScope {
                target: Some(policy_scope::Target::Department("Computing".into())),
                within_department: None,
            }),
            ..Default::default()
        })
    };
    let initial = current(&mut reader).await;
    let failed = request(&initial, "atomic failure", vec![grant("administer", "Grant"), grant("bad", "Unknown")]);
    assert_eq!(policy.apply(authenticate(failed, &admin.token, true)).await.unwrap_err().code(), Code::InvalidArgument);
    assert_eq!(current(&mut reader).await, initial);

    let department_access = |name: &str, kind, enabled| {
        policy_change::Change::SetDepartmentAccess(marmot::wire::DepartmentAccess {
            name: name.into(),
            department: "Computing".into(),
            account: "Chair".into(),
            kind,
            source: None,
            enabled,
        })
    };
    use marmot::wire::department_access::Kind;
    let seed = request(
        &initial,
        "grant chair",
        vec![
            department_access("chair", Kind::Chair as i32, true),
            policy_change::Change::IssueGrant(SchedulingGrant {
                name: "manage shared tag".into(),
                grantee: "Chair".into(),
                action: "RoomGroup".into(),
                scope: Some(PolicyScope {
                    target: Some(policy_scope::Target::Record("room_tag/Shared".into())),
                    within_department: None,
                }),
                ..Default::default()
            }),
            policy_change::Change::IssueGrant(SchedulingGrant {
                name: "manage shared times".into(),
                grantee: "Chair".into(),
                action: "SlotGroup".into(),
                scope: Some(PolicyScope {
                    target: Some(policy_scope::Target::Record("slot_tag/Shared times".into())),
                    within_department: None,
                }),
                ..Default::default()
            }),
            grant("placement", "Placement"),
            policy_change::Change::IssueGrant(SchedulingGrant {
                name: "000 exact preferences".into(),
                grantee: "Chair".into(),
                action: "FacultyPreferences".into(),
                delegable: true,
                scope: Some(PolicyScope {
                    target: Some(policy_scope::Target::Record("preferences/Chair".into())),
                    within_department: None,
                }),
                ..Default::default()
            }),
            policy_change::Change::SetProtectedScorePrefix(10),
        ],
    );
    let duplicate = request(
        &initial,
        "duplicate policy name",
        vec![grant("duplicate", "Grant"), grant("duplicate", "FacultyPreferences")],
    );
    let invalid = policy.apply(authenticate(duplicate, &admin.token, true)).await.unwrap_err();
    assert_eq!(invalid.code(), Code::InvalidArgument);
    assert!(invalid.message().contains("policy operation 2"));
    assert_eq!(current(&mut reader).await, initial);
    let bad_name = request(&initial, "invalid grant name", vec![grant("bad\0name", "Grant")]);
    assert_eq!(
        policy.preview(authenticate(bad_name, &admin.token, true)).await.unwrap_err().code(),
        Code::InvalidArgument
    );
    let prospective = policy.preview(authenticate(seed.clone(), &admin.token, true)).await.unwrap().into_inner();
    assert_eq!(current(&mut reader).await, initial);
    let mut stale_expansion = seed.clone();
    stale_expansion.expected_result_hash = Some(vec![0; 32]);
    assert_eq!(
        policy.apply(authenticate(stale_expansion, &admin.token, true)).await.unwrap_err().code(),
        Code::Aborted
    );
    assert_eq!(current(&mut reader).await, initial);
    let mut seed = seed;
    seed.expected_result_hash = Some(Sha256::digest(prospective.encode_to_vec()).to_vec());
    let root = policy.apply(authenticate(seed.clone(), &admin.token, true)).await.unwrap().into_inner();
    assert_eq!(policy.apply(authenticate(seed, &admin.token, true)).await.unwrap().into_inner(), root);
    assert_eq!(reader.get_root(Empty {}).await.unwrap().into_inner(), root);

    let active = current(&mut reader).await;
    assert!(active.grants.iter().any(|grant| grant.name == "department-access/chair/ManageFacultyEditing"));
    policy
        .apply(authenticate(
            request(
                &active,
                "own preferences",
                vec![department_access("self", Kind::FacultyOwnPreferences as i32, true)],
            ),
            &chair.token,
            false,
        ))
        .await
        .unwrap();
    let with_own = current(&mut reader).await;
    let own = with_own.grants.iter().find(|grant| grant.name == "department-access/self/FacultyPreferences").unwrap();
    assert_eq!(own.scope.as_ref().unwrap().within_department.as_deref(), Some("Computing"));
    assert_eq!(own.parent.as_deref(), Some("department-access/chair/AppointPreferenceEditor"));
    policy
        .apply(authenticate(
            request(
                &with_own,
                "withdraw own preferences",
                vec![department_access("self", Kind::FacultyOwnPreferences as i32, false)],
            ),
            &chair.token,
            false,
        ))
        .await
        .unwrap();
    assert_eq!(current(&mut reader).await, active);
    assert_eq!(active.protected_score_prefix, 10);
    assert!(active.grants.iter().all(|grant| grant.issuer == "Admin"));
    let delegate = |record: &str| {
        policy_change::Change::IssueGrant(SchedulingGrant {
            name: "outside".into(),
            grantee: "Outside".into(),
            issuer: "spoofed".into(),
            parent: Some("department-access/chair/FacultyPreferences".into()),
            action: "FacultyPreferences".into(),
            scope: Some(PolicyScope {
                target: Some(policy_scope::Target::Record(record.into())),
                within_department: None,
            }),
            delegable: false,
        })
    };
    let too_broad = request(&active, "outside department", vec![delegate("preferences/Outside")]);
    assert_eq!(
        policy.apply(authenticate(too_broad, &chair.token, false)).await.unwrap_err().code(),
        Code::PermissionDenied
    );
    let narrower = request(&active, "delegate", vec![delegate("preferences/Chair")]);
    policy.apply(authenticate(narrower, &chair.token, false)).await.unwrap();
    let delegated = current(&mut reader).await;
    assert_eq!(delegated.grants.iter().find(|grant| grant.name == "outside").unwrap().issuer, "Chair");
    accounts
        .set_password(SetPasswordRequest {
            token: admin.token.clone(),
            acting_as_college_admin: true,
            account: "Outside".into(),
            password: Some("outside".into()),
        })
        .await
        .unwrap();
    let outside = accounts
        .login(LoginRequest { account: "Outside".into(), password: "outside".into() })
        .await
        .unwrap()
        .into_inner();
    let mut delegate_writer = SchedulingClient::connect(endpoint.clone()).await.unwrap();
    let list = |days| Record {
        value: Some(Value::Preferences(marmot::wire::FacultyPreferenceList {
            faculty: "Chair".into(),
            days,
            requests: vec![],
        })),
    };
    let preference = |id: &str, before, after| {
        let mut request = Request::new(CommitRequest {
            operation_id: id.as_bytes().to_vec(),
            term: "Fall 2027".into(),
            changes: vec![Change { rename: false, before, after: Some(after) }],
            ..Default::default()
        });
        request.metadata_mut().insert_bin("marmot-session-bin", MetadataValue::from_bytes(&outside.token));
        request
    };
    delegate_writer.commit(preference("create preference", None, list(1))).await.unwrap();
    let close = |closed| {
        policy_change::Change::SetClosure(SchedulingClosure {
            department: Some("Computing".into()),
            closed,
            note: None,
        })
    };
    let stale = request(&active, "stale closure", vec![close(true)]);
    assert_eq!(policy.apply(authenticate(stale, &chair.token, false)).await.unwrap_err().code(), Code::Aborted);
    policy.apply(authenticate(request(&delegated, "submit", vec![close(true)]), &chair.token, false)).await.unwrap();
    let closed = current(&mut reader).await;
    assert_eq!(closed.closed_departments, ["Computing"]);
    assert_eq!(closed.grants, delegated.grants);
    assert_eq!(
        delegate_writer.commit(preference("closed edit", Some(list(1)), list(2))).await.unwrap_err().code(),
        Code::PermissionDenied
    );

    let freeze = |closed| policy_change::Change::SetClosure(SchedulingClosure { department: None, closed, note: None });
    let freeze_request = request(&closed, "freeze term", vec![freeze(true)]);
    assert_eq!(
        policy.apply(authenticate(freeze_request.clone(), &admin.token, false)).await.unwrap_err().code(),
        Code::PermissionDenied
    );
    policy.apply(authenticate(freeze_request, &admin.token, true)).await.unwrap();
    let frozen = current(&mut reader).await;
    assert!(frozen.term_closed);
    assert_eq!(frozen.grants, delegated.grants);
    let rejected = preference("term closed delegate edit", Some(list(1)), list(2));
    let cache = marmot::sync_client::SnapshotCache::load(&mut reader).await.unwrap();
    assert!(matches!(
        preview_commit(&cache.snapshot(), rejected.get_ref(), "Outside", false),
        Err(marmot::transactions::CommitError::ActionDenied { .. })
    ));
    assert_eq!(delegate_writer.commit(rejected).await.unwrap_err().code(), Code::PermissionDenied);
    let chair_revoke =
        request(&frozen, "term closed chair revoke", vec![policy_change::Change::RevokeGrant("outside".into())]);
    assert_eq!(
        policy.apply(authenticate(chair_revoke, &chair.token, false)).await.unwrap_err().code(),
        Code::PermissionDenied
    );
    let admin_edit = preference("college edit while frozen", Some(list(1)), list(3)).into_inner();
    writer.commit(admin_edit).await.unwrap();
    accounts
        .set_password(SetPasswordRequest {
            token: outside.token.clone(),
            account: "Outside".into(),
            password: Some("outside updated during freeze".into()),
            acting_as_college_admin: false,
        })
        .await
        .unwrap();
    policy.apply(authenticate(request(&frozen, "reopen term", vec![freeze(false)]), &admin.token, true)).await.unwrap();
    let closed = current(&mut reader).await;
    assert!(!closed.term_closed);
    assert_eq!(closed.closed_departments, ["Computing"]);
    assert_eq!(
        delegate_writer.commit(preference("department still closed", Some(list(3)), list(2))).await.unwrap_err().code(),
        Code::PermissionDenied
    );

    let reopen = request(&closed, "reopen", vec![close(false)]);
    assert_eq!(
        policy.apply(authenticate(reopen.clone(), &chair.token, false)).await.unwrap_err().code(),
        Code::PermissionDenied
    );
    policy.apply(authenticate(reopen, &admin.token, true)).await.unwrap();
    assert!(current(&mut reader).await.closed_departments.is_empty());
    delegate_writer.commit(preference("open edit", Some(list(3)), list(2))).await.unwrap();

    let edit_time = Change {
        before: Some(Record { value: Some(Value::Meeting(meeting.clone())) }),
        after: Some(Record { value: Some(Value::Meeting(Meeting { slots: vec![], ..meeting.clone() })) }),
        rename: false,
    };
    let remove_assignment = Change {
        before: Some(Record { value: Some(Value::Assignment(assignment.clone())) }),
        after: None,
        rename: false,
    };
    let chair_commit = |id: &str, changes| {
        let mut request = Request::new(CommitRequest {
            operation_id: id.as_bytes().to_vec(),
            term: "Fall 2027".into(),
            changes,
            ..Default::default()
        });
        request.metadata_mut().insert_bin("marmot-session-bin", MetadataValue::from_bytes(&chair.token));
        request
    };
    let group = |name: &str, priority, includes| {
        Value::ConflictGroup(ConflictGroup {
            name: name.into(),
            department: "Computing".into(),
            program: "Computing major".into(),
            priority,
            includes,
            courses: vec!["CS 1010".into()],
            ..Default::default()
        })
    };
    let add_rule = |value| Change { before: None, after: Some(Record { value: Some(value) }), rename: false };
    let soft = group("Core", 4, vec![]);
    delegate_writer.commit(chair_commit("ordinary curriculum", vec![add_rule(soft.clone())])).await.unwrap();
    let hard = group("Hard", 0, vec!["Core".into()]);
    let anti = Value::AntiConflict(AntiConflict {
        department: "Computing".into(),
        program: "Computing major".into(),
        name: "Match".into(),
        section: "CS 1010-01".into(),
        courses: vec!["MATH 1010".into()],
        ..Default::default()
    });
    for (id, rule) in [("hard group", hard.clone()), ("hard matching", anti)] {
        assert_eq!(
            delegate_writer.commit(chair_commit(id, vec![add_rule(rule)])).await.unwrap_err().code(),
            Code::PermissionDenied
        );
    }
    writer
        .commit(CommitRequest {
            operation_id: b"administrator hard group".to_vec(),
            term: "Fall 2027".into(),
            changes: vec![add_rule(hard)],
            ..Default::default()
        })
        .await
        .unwrap();
    let mut edit = add_rule(group("Core", 4, vec![]));
    edit.before = Some(Record { value: Some(soft) });
    if let Some(Value::ConflictGroup(group)) = edit.after.as_mut().and_then(|r| r.value.as_mut()) {
        group.courses.push("MATH 1010".into());
    }
    assert_eq!(
        delegate_writer.commit(chair_commit("change hard membership indirectly", vec![edit])).await.unwrap_err().code(),
        Code::PermissionDenied
    );
    let cross_listing = Change {
        before: None,
        after: Some(Record {
            value: Some(Value::Section(marmot::wire::Section {
                code: "CS 1010-02".into(),
                course: "CS 1010".into(),
                ..Default::default()
            })),
        }),
        rename: false,
    };
    let link = Change {
        before: None,
        after: Some(Record {
            value: Some(Value::SectionMeeting(marmot::wire::SectionMeeting {
                code: "CS 1010-02.1".into(),
                meeting: "MATH 1010-01.1".into(),
                reason: "Shared".into(),
                ..Default::default()
            })),
        }),
        rename: false,
    };
    assert_eq!(
        delegate_writer
            .commit(chair_commit("cross-list math section", vec![cross_listing.clone(), link.clone()]))
            .await
            .unwrap_err()
            .code(),
        Code::PermissionDenied
    );
    let open = current(&mut reader).await;
    let math_closure = |closed| {
        policy_change::Change::SetClosure(SchedulingClosure { department: Some("Math".into()), closed, note: None })
    };
    policy
        .apply(authenticate(
            request(
                &open,
                "grant math listing while closed",
                vec![
                    policy_change::Change::IssueGrant(SchedulingGrant {
                        name: "math listing".into(),
                        grantee: "Chair".into(),
                        action: "SectionListings".into(),
                        scope: Some(PolicyScope {
                            target: Some(policy_scope::Target::Record("meeting/MATH 1010-01.1".into())),
                            within_department: None,
                        }),
                        ..Default::default()
                    }),
                    policy_change::Change::IssueGrant(SchedulingGrant {
                        name: "manage math join".into(),
                        grantee: "Chair".into(),
                        action: "ManageMeetingJoin".into(),
                        scope: Some(PolicyScope {
                            target: Some(policy_scope::Target::Department("Math".into())),
                            within_department: None,
                        }),
                        ..Default::default()
                    }),
                    grant("share computing", "SharedMeeting"),
                    policy_change::Change::IssueGrant(SchedulingGrant {
                        name: "share math".into(),
                        grantee: "Chair".into(),
                        action: "SharedMeeting".into(),
                        scope: Some(PolicyScope {
                            target: Some(policy_scope::Target::Record("meeting/MATH 1010-01.1".into())),
                            within_department: None,
                        }),
                        ..Default::default()
                    }),
                    math_closure(true),
                ],
            ),
            &admin.token,
            true,
        ))
        .await
        .unwrap();
    assert_eq!(
        delegate_writer
            .commit(chair_commit("cross-list math section", vec![cross_listing.clone(), link.clone()]))
            .await
            .unwrap_err()
            .code(),
        Code::PermissionDenied
    );
    let closed = current(&mut reader).await;
    policy
        .apply(authenticate(request(&closed, "reopen math listing", vec![math_closure(false)]), &admin.token, true))
        .await
        .unwrap();
    delegate_writer.commit(chair_commit("cross-list math section", vec![cross_listing, link])).await.unwrap();

    let remove_room = Change {
        before: Some(Record { value: Some(Value::RoomTag(shared.clone())) }),
        after: Some(Record { value: Some(Value::RoomTag(marmot::wire::RoomTag { rooms: vec![], ..shared })) }),
        rename: false,
    };
    assert_eq!(
        delegate_writer.commit(chair_commit("narrow peer room options", vec![remove_room])).await.unwrap_err().code(),
        Code::PermissionDenied
    );
    let change_time_group = Change {
        before: Some(Record { value: Some(Value::SlotTag(shared_time.clone())) }),
        after: Some(Record {
            value: Some(Value::SlotTag(marmot::wire::SlotTag { slots: vec!["M1000".into()], ..shared_time })),
        }),
        rename: false,
    };
    assert_eq!(
        delegate_writer
            .commit(chair_commit("change peer time options", vec![change_time_group]))
            .await
            .unwrap_err()
            .code(),
        Code::PermissionDenied
    );
    let open = current(&mut reader).await;
    policy
        .apply(authenticate(
            request(
                &open,
                "personal placement only",
                vec![
                    policy_change::Change::RevokeGrant("placement".into()),
                    grant("personal", "PersonalPlacement"),
                    policy_change::Change::SetProtectedScorePrefix(0),
                ],
            ),
            &admin.token,
            true,
        ))
        .await
        .unwrap();
    let avoid = |faculty: &str| Record {
        value: Some(Value::Preferences(marmot::wire::FacultyPreferenceList {
            faculty: faculty.into(),
            days: 1,
            requests: vec![marmot::wire::FacultyPreference {
                kind: marmot::wire::PreferenceKind::AvoidTimeSlot as i32,
                slot: Some("M1000".into()),
                ..Default::default()
            }],
        })),
    };
    let admin_edit = |operation: &str, changes| CommitRequest {
        operation_id: operation.as_bytes().to_vec(),
        term: "Fall 2027".into(),
        changes,
        ..Default::default()
    };
    let change_record = |before, after| Change { before, after, rename: false };
    writer
        .commit(admin_edit("seed personal preference", vec![change_record(Some(list(2)), Some(avoid("Chair")))]))
        .await
        .unwrap();
    let moved = marmot::wire::Assignment { slot: "M1000".into(), ..assignment.clone() };
    let assignment_edit = |before, after| Change {
        before: Some(Record { value: Some(Value::Assignment(before)) }),
        after: Some(Record { value: Some(Value::Assignment(after)) }),
        rename: false,
    };
    let move_request = chair_commit("personal move", vec![assignment_edit(assignment.clone(), moved.clone())]);
    let cache = marmot::sync_client::SnapshotCache::load(&mut reader).await.unwrap();
    let delta =
        preview_commit(&cache.snapshot(), move_request.get_ref(), "Chair", false).unwrap().unwrap().expected_delta;
    assert_eq!(delta[..10], [0; 10]);
    assert!(delta[10..].iter().any(|&count| count > 0));
    let mixed = chair_commit(
        "personal move plus inputs",
        vec![assignment_edit(assignment.clone(), moved.clone()), change_record(Some(avoid("Chair")), Some(list(1)))],
    );
    let delta = preview_commit(&cache.snapshot(), mixed.get_ref(), "Chair", false).unwrap().unwrap().expected_delta;
    assert_eq!(delta, [0; 50]);
    delegate_writer.commit(mixed).await.unwrap();
    delegate_writer
        .commit(chair_commit(
            "personal return with preferences",
            vec![
                assignment_edit(moved.clone(), assignment.clone()),
                change_record(Some(list(1)), Some(avoid("Chair"))),
            ],
        ))
        .await
        .unwrap();

    let original_section = Record { value: Some(Value::Section(section.clone())) };
    let mut team = section.clone();
    team.faculty.push("Outside".into());
    let team = Record { value: Some(Value::Section(team)) };
    let mut peer_preference = avoid("Outside");
    if let Some(Value::Preferences(list)) = &mut peer_preference.value {
        list.requests[0].slot = Some("M0900".into());
    }
    writer
        .commit(admin_edit(
            "seed team teacher preference",
            vec![
                change_record(Some(original_section.clone()), Some(team.clone())),
                change_record(None, Some(peer_preference.clone())),
                change_record(Some(avoid("Chair")), None),
            ],
        ))
        .await
        .unwrap();
    let peer_effect =
        chair_commit("change team teacher preference score", vec![assignment_edit(assignment.clone(), moved)]);
    let cache = marmot::sync_client::SnapshotCache::load(&mut reader).await.unwrap();
    assert!(matches!(
        preview_commit(&cache.snapshot(), peer_effect.get_ref(), "Chair", false),
        Err(marmot::transactions::CommitError::PersonalScore(message)) if message.contains("outside the acting faculty")
    ));
    assert_eq!(delegate_writer.commit(peer_effect).await.unwrap_err().code(), Code::PermissionDenied);
    writer
        .commit(admin_edit(
            "restore individual teacher",
            vec![
                change_record(Some(team), Some(original_section)),
                change_record(Some(peer_preference), None),
                change_record(None, Some(avoid("Chair"))),
            ],
        ))
        .await
        .unwrap();

    let unplace = chair_commit("personal unplacement", vec![remove_assignment.clone()]);
    let cache = marmot::sync_client::SnapshotCache::load(&mut reader).await.unwrap();
    assert!(matches!(
        preview_commit(&cache.snapshot(), unplace.get_ref(), "Chair", false),
        Err(marmot::transactions::CommitError::PersonalScore(message)) if message.contains("curriculum priority 0")
    ));
    assert_eq!(delegate_writer.commit(unplace).await.unwrap_err().code(), Code::PermissionDenied);
    let open = current(&mut reader).await;
    policy
        .apply(authenticate(
            request(
                &open,
                "restore placement window",
                vec![grant("placement", "Placement"), policy_change::Change::SetProtectedScorePrefix(10)],
            ),
            &admin.token,
            true,
        ))
        .await
        .unwrap();

    let mut delete_placement_grant = match grant("placement lifecycle", "Placement") {
        policy_change::Change::IssueGrant(grant) => grant,
        _ => unreachable!(),
    };
    delete_placement_grant.scope =
        Some(PolicyScope { target: Some(policy_scope::Target::Record("placement".into())), within_department: None });
    let open = current(&mut reader).await;
    policy
        .apply(authenticate(
            request(
                &open,
                "grant placement lifecycle",
                vec![policy_change::Change::IssueGrant(delete_placement_grant)],
            ),
            &admin.token,
            true,
        ))
        .await
        .unwrap();
    let drop_placement = chair_commit(
        "remove placement during protected edit",
        vec![
            remove_assignment.clone(),
            Change {
                before: Some(Record { value: Some(Value::Placement(marmot::wire::Placement {})) }),
                after: None,
                rename: false,
            },
        ],
    );
    let cache = marmot::sync_client::SnapshotCache::load(&mut reader).await.unwrap();
    let removal = preview_commit(&cache.snapshot(), drop_placement.get_ref(), "Chair", false);
    assert!(
        matches!(removal, Err(marmot::transactions::CommitError::ProtectedScore { priority: 0, before: 1, after: 2 })),
        "{removal:?}"
    );
    let reviewed_removal = preview_commit(&cache.snapshot(), drop_placement.get_ref(), "Admin", true).unwrap().unwrap();
    assert_eq!(reviewed_removal.expected_delta[0], 1);
    assert_eq!(delegate_writer.commit(drop_placement).await.unwrap_err().code(), Code::PermissionDenied);

    assert_eq!(
        delegate_writer
            .commit(chair_commit("implicit displacement", vec![edit_time.clone()]))
            .await
            .unwrap_err()
            .code(),
        Code::InvalidArgument
    );
    let protected = chair_commit("protected delta", vec![edit_time.clone(), remove_assignment.clone()]);
    let cache = marmot::sync_client::SnapshotCache::load(&mut reader).await.unwrap();
    assert!(matches!(
        preview_commit(&cache.snapshot(), protected.get_ref(), "Chair", false),
        Err(marmot::transactions::CommitError::ProtectedScore { priority: 0, before: 1, after: 2 })
    ));
    assert!(
        marmot::transactions::preview_commit_with_score_guard(
            &cache.snapshot(),
            protected.get_ref(),
            "Chair",
            false,
            false,
            None,
        )
        .is_ok()
    );
    let denied = delegate_writer.commit(protected).await.unwrap_err();
    assert_eq!(denied.code(), Code::PermissionDenied);
    assert_eq!(denied.message(), "protected score at priority 0 would worsen from 1 to 2");
    let open = current(&mut reader).await;
    policy
        .apply(authenticate(
            request(
                &open,
                "protect placement on edited input",
                vec![policy_change::Change::SetScoreProtection(marmot::wire::ScoreProtection {
                    prefix: 10,
                    placement_only: true,
                })],
            ),
            &admin.token,
            true,
        ))
        .await
        .unwrap();
    let active = current(&mut reader).await;
    assert_eq!(active.protected_score_prefix, 10);
    assert!(active.protect_placement_only);
    delegate_writer
        .commit(chair_commit("reviewed displacement", vec![edit_time.clone(), remove_assignment]))
        .await
        .unwrap();

    let mut room_section = meeting;
    room_section.slots = vec!["M0900".into()];
    room_section.rooms = vec!["Lab".into()];
    room_section.requires_room = true;
    let room_options = Change {
        before: edit_time.after,
        after: Some(Record { value: Some(Value::Meeting(room_section.clone())) }),
        rename: false,
    };
    let room_grant = |name: &str, action: &str| {
        policy_change::Change::IssueGrant(SchedulingGrant {
            name: name.into(),
            grantee: "Chair".into(),
            action: action.into(),
            scope: Some(PolicyScope {
                target: Some(policy_scope::Target::Record("room/Lab".into())),
                within_department: None,
            }),
            ..Default::default()
        })
    };
    assert_eq!(
        delegate_writer.commit(chair_commit("specify room", vec![room_options.clone()])).await.unwrap_err().code(),
        Code::PermissionDenied
    );
    let open = current(&mut reader).await;
    policy
        .apply(authenticate(
            request(&open, "release room options", vec![room_grant("specify lab", "SpecifyRoom")]),
            &admin.token,
            true,
        ))
        .await
        .unwrap();
    let restricted = chair_commit("restricted room", vec![room_options.clone()]);
    let cache = marmot::sync_client::SnapshotCache::load(&mut reader).await.unwrap();
    assert!(matches!(
        preview_commit(&cache.snapshot(), restricted.get_ref(), "Chair", false),
        Err(marmot::transactions::CommitError::ActionDenied {
            action: marmot::authorization::Action::OverrideRoomAllocation,
            ..
        })
    ));
    assert_eq!(delegate_writer.commit(restricted).await.unwrap_err().code(), Code::PermissionDenied);
    let mut via_tag = room_options.clone();
    via_tag.after = Some(Record {
        value: Some(Value::Meeting(Meeting {
            rooms: vec![],
            room_tags: vec!["Shared".into()],
            ..room_section.clone()
        })),
    });
    assert_eq!(
        delegate_writer.commit(chair_commit("restricted via tag", vec![via_tag])).await.unwrap_err().code(),
        Code::PermissionDenied
    );
    let open = current(&mut reader).await;
    policy
        .apply(authenticate(
            request(&open, "override allocation", vec![room_grant("open lab", "OverrideRoomAllocation")]),
            &admin.token,
            true,
        ))
        .await
        .unwrap();
    delegate_writer.commit(chair_commit("specify room", vec![room_options])).await.unwrap();

    let place = Change {
        before: None,
        after: Some(Record {
            value: Some(Value::Assignment(marmot::wire::Assignment {
                section: room_section.code.clone(),
                slot: "M0900".into(),
                room: Some("Lab".into()),
            })),
        }),
        rename: false,
    };
    assert_eq!(
        delegate_writer.commit(chair_commit("place in lab", vec![place.clone()])).await.unwrap_err().code(),
        Code::PermissionDenied
    );
    let open = current(&mut reader).await;
    policy
        .apply(authenticate(
            request(&open, "release room occupancy", vec![room_grant("place in lab", "PlaceInRoom")]),
            &admin.token,
            true,
        ))
        .await
        .unwrap();
    delegate_writer.commit(chair_commit("place in lab", vec![place])).await.unwrap();
    let open = current(&mut reader).await;
    policy
        .apply(authenticate(
            request(&open, "grant room identity edit", vec![room_grant("rename lab", "Room")]),
            &admin.token,
            true,
        ))
        .await
        .unwrap();
    let lab = marmot::wire::Room { name: "Lab".into(), departments: vec!["Math".into()], ..Default::default() };
    let clear = change_record(
        Some(Record { value: Some(Value::Room(lab.clone())) }),
        Some(Record { value: Some(Value::Room(marmot::wire::Room { departments: vec![], ..lab.clone() })) }),
    );
    assert_eq!(
        delegate_writer.commit(chair_commit("clear room allocation", vec![clear])).await.unwrap_err().code(),
        Code::PermissionDenied
    );
    let tagged = Meeting {
        rooms: Vec::new(),
        room_tags: vec!["Shared".into()],
        slots: vec!["M0900".into(), "M1000".into()],
        ..room_section.clone()
    };
    let incumbent =
        marmot::wire::Assignment { section: room_section.code.clone(), slot: "M0900".into(), room: Some("Lab".into()) };
    let moved = marmot::wire::Assignment { slot: "M1000".into(), ..incumbent.clone() };
    let tag = marmot::wire::RoomTag { name: "Shared".into(), rooms: vec!["Lab".into()] };
    let rename_facilities = chair_commit(
        "rename facilities and edit section selectors",
        vec![
            Change {
                before: Some(Record { value: Some(Value::Room(lab.clone())) }),
                after: Some(Record { value: Some(Value::Room(marmot::wire::Room { name: "Lab 2".into(), ..lab })) }),
                rename: true,
            },
            Change {
                before: Some(Record { value: Some(Value::RoomTag(tag.clone())) }),
                after: Some(Record {
                    value: Some(Value::RoomTag(marmot::wire::RoomTag { name: "Shared Labs".into(), ..tag })),
                }),
                rename: true,
            },
            change_record(
                Some(Record { value: Some(Value::Meeting(room_section)) }),
                Some(Record { value: Some(Value::Meeting(tagged)) }),
            ),
            assignment_edit(incumbent, moved),
        ],
    );
    let cache = marmot::sync_client::SnapshotCache::load(&mut reader).await.unwrap();
    preview_commit(&cache.snapshot(), rename_facilities.get_ref(), "Chair", false).unwrap();
    delegate_writer.commit(rename_facilities).await.unwrap();
    let records = reader.bulk_load(Empty {}).await.unwrap().into_inner();
    assert!(records.leaves.iter().any(|leaf| matches!(
        Record::decode(leaf.value.as_slice()).unwrap().value,
        Some(Value::Assignment(assignment)) if assignment.section == "CS 1010-01.1" && assignment.slot == "M1000"
            && assignment.room.as_deref() == Some("Lab 2")
    )));
    // Both departments can independently review a claim against the same
    // vacant room. Their assignment keys are disjoint, so occupancy must
    // decide the race after the first claim commits.
    let annex = "Shared Annex";
    let math = "MATH 1010-01.1";
    let computing = "CS 1010-01.1";
    let mut release = vec![change_record(
        None,
        Some(Record { value: Some(Value::Room(marmot::wire::Room { name: annex.into(), ..Default::default() })) }),
    )];
    for code in [computing, math, "CS 1010-02.1"] {
        let section = records
            .leaves
            .iter()
            .filter(|leaf| {
                leaf.path.as_ref().is_some_and(|path| path.keys.first().is_some_and(|key| key == b"meeting"))
            })
            .find_map(|leaf| match Record::decode(leaf.value.as_slice()).unwrap().value {
                Some(Value::Meeting(section)) if section.code == code => Some(section),
                _ => None,
            })
            .unwrap();
        let mut expanded = section.clone();
        expanded.rooms.push(annex.into());
        release.push(change_record(
            Some(Record { value: Some(Value::Meeting(section)) }),
            Some(Record { value: Some(Value::Meeting(expanded)) }),
        ));
    }
    writer.commit(admin_edit("make annex eligible", release)).await.unwrap();
    let open = current(&mut reader).await;
    let annex_grant = |name: &str, grantee: &str, action: &str, target| {
        policy_change::Change::IssueGrant(SchedulingGrant {
            name: name.into(),
            grantee: grantee.into(),
            action: action.into(),
            scope: Some(PolicyScope { target: Some(target), within_department: None }),
            ..Default::default()
        })
    };
    policy
        .apply(authenticate(
            request(
                &open,
                "release annex to both departments",
                vec![
                    annex_grant(
                        "math placements",
                        "Outside",
                        "Placement",
                        policy_scope::Target::Department("Math".into()),
                    ),
                    annex_grant(
                        "computing annex",
                        "Chair",
                        "PlaceInRoom",
                        policy_scope::Target::Record(format!("room/{annex}")),
                    ),
                    annex_grant(
                        "math annex",
                        "Outside",
                        "PlaceInRoom",
                        policy_scope::Target::Record(format!("room/{annex}")),
                    ),
                    policy_change::Change::SetProtectedScorePrefix(10),
                ],
            ),
            &admin.token,
            true,
        ))
        .await
        .unwrap();
    let claim =
        |code: &str| marmot::wire::Assignment { section: code.into(), slot: "M0900".into(), room: Some(annex.into()) };
    let mut computing_claim = chair_commit(
        "computing annex claim",
        vec![assignment_edit(
            marmot::wire::Assignment { section: computing.into(), slot: "M1000".into(), room: Some("Lab 2".into()) },
            claim(computing),
        )],
    );
    let mut math_claim = Request::new(admin_edit(
        "math annex claim",
        vec![change_record(None, Some(Record { value: Some(Value::Assignment(claim(math))) }))],
    ));
    math_claim.metadata_mut().insert_bin("marmot-session-bin", MetadataValue::from_bytes(&outside.token));
    let cache = marmot::sync_client::SnapshotCache::load(&mut reader).await.unwrap();
    let computing_review =
        preview_commit(&cache.snapshot(), computing_claim.get_ref(), "Chair", false).unwrap().unwrap();
    let math_review = preview_commit(&cache.snapshot(), math_claim.get_ref(), "Outside", false).unwrap().unwrap();
    computing_claim.get_mut().score_review = Some(computing_review);
    math_claim.get_mut().score_review = Some(math_review);
    let mut other_writer = delegate_writer.clone();
    let (computing_result, math_result) =
        tokio::join!(delegate_writer.commit(computing_claim), other_writer.commit(math_claim),);
    let (winner, failure, winner_section) = match (computing_result, math_result) {
        (Ok(winner), Err(failure)) => (winner, failure, computing),
        (Err(failure), Ok(winner)) => (winner, failure, math),
        _ => panic!("exactly one claim can occupy the released room"),
    };
    assert_eq!(failure.code(), Code::InvalidArgument);
    assert!(failure.message().contains("placement conflict"));
    let accepted = reader.bulk_load(Empty {}).await.unwrap().into_inner();
    assert_eq!(accepted.root, Some(winner.into_inner()));
    let occupants: Vec<_> = accepted
        .leaves
        .iter()
        .filter_map(|leaf| match Record::decode(leaf.value.as_slice()).unwrap().value {
            Some(Value::Assignment(assignment)) if assignment.room.as_deref() == Some(annex) => {
                Some(assignment.section)
            }
            _ => None,
        })
        .collect();
    assert_eq!(occupants, [winner_section]);

    let open = current(&mut reader).await;
    policy
        .apply(authenticate(
            request(&open, "enable peer edits", vec![department_access("peer", Kind::FacultyPeerEdits as i32, true)]),
            &admin.token,
            true,
        ))
        .await
        .unwrap();
    assert!(current(&mut reader).await.grants.iter().any(|grant| grant.name.starts_with("department-access/peer/")));
    let faculty = |name: &str, department: &str| Record {
        value: Some(Value::Faculty(Faculty { name: name.into(), department: department.into(), ..Default::default() })),
    };
    writer
        .commit(admin_edit(
            "rename active chair",
            vec![Change {
                before: Some(faculty("Chair", "Computing")),
                after: Some(faculty("Renamed Chair", "Computing")),
                rename: true,
            }],
        ))
        .await
        .unwrap();
    let renamed = current(&mut reader).await;
    assert!(
        renamed
            .grants
            .iter()
            .any(|grant| grant.name.starts_with("department-access/peer/") && grant.grantee == "Renamed Chair")
    );
    let outside_grant = renamed.grants.iter().find(|grant| grant.name == "outside").unwrap();
    assert_eq!(outside_grant.issuer, "Renamed Chair");
    assert_eq!(
        outside_grant.scope.as_ref().unwrap().target,
        Some(policy_scope::Target::Record("preferences/Renamed Chair".into()))
    );
    let renamed_preferences = |days| Record {
        value: Some(Value::Preferences(marmot::wire::FacultyPreferenceList {
            faculty: "Renamed Chair".into(),
            days,
            requests: vec![marmot::wire::FacultyPreference {
                kind: marmot::wire::PreferenceKind::AvoidTimeSlot as i32,
                slot: Some("M1000".into()),
                ..Default::default()
            }],
        })),
    };
    delegate_writer
        .commit(preference("edit after chair rename", Some(renamed_preferences(1)), renamed_preferences(2)))
        .await
        .unwrap();

    writer
        .commit(admin_edit(
            "transfer faculty",
            vec![change_record(Some(faculty("Renamed Chair", "Computing")), Some(faculty("Renamed Chair", "Math")))],
        ))
        .await
        .unwrap();
    let transferred = current(&mut reader).await;
    assert!(!transferred.grants.iter().any(|grant| grant.name.starts_with("department-access/peer/")));
    assert!(transferred.grants.iter().any(|grant| grant.name == "specify lab"));
    let roles = RoleConfiguration {
        groups: vec![PolicyGroup { name: "editors".into(), accounts: vec!["Renamed Chair".into()] }],
        roles: vec![PolicyRole { name: "directory".into(), actions: vec!["FacultyProfile".into()] }],
        assignments: vec![PolicyRoleAssignment {
            name: "editors directory".into(),
            role: "directory".into(),
            group: Some("editors".into()),
            scope: Some(PolicyScope { target: Some(policy_scope::Target::Term(Empty {})), within_department: None }),
            ..Default::default()
        }],
    };
    let install = policy_change::Change::InstallCustomPolicy(CustomPolicy {
        name: "protect one profile".into(),
        source: r#"forbid(principal in PolicyGroup::"editors", action == Action::"FacultyProfile",
            resource == Faculty::"Renamed Chair");"#
            .into(),
        ..Default::default()
    });
    let mut config =
        request(&transferred, "authorize group", vec![policy_change::Change::SetRoleConfiguration(roles), install]);
    let preview = policy.preview(authenticate(config.clone(), &admin.token, true)).await.unwrap().into_inner();
    assert_eq!(current(&mut reader).await, transferred);
    assert_eq!(preview.custom_policies[0].author, "Admin");
    assert!(
        preview.grants.iter().any(|g| g.name.starts_with("role/editors directory/") && g.grantee == "Renamed Chair")
    );
    config.expected_result_hash = Some(Sha256::digest(preview.encode_to_vec()).to_vec());
    policy.apply(authenticate(config, &admin.token, true)).await.unwrap();
    let values = reader
        .bulk_load(Empty {})
        .await
        .unwrap()
        .into_inner()
        .leaves
        .into_iter()
        .filter_map(|leaf| {
            let value = Record::decode(leaf.value.as_slice()).unwrap().value?;
            Some((record_key(&value)?, value))
        })
        .collect();
    let authority = GrantBook::from_wire("Fall 2027".into(), current(&mut reader).await)
        .unwrap()
        .prepare_inspection(&values)
        .unwrap();
    assert!(!authority.inspect("Renamed Chair", false, Action::FacultyProfile, "faculty/Renamed Chair", None).unwrap());
    let next = current(&mut reader).await;
    let drop_group = request(
        &next,
        "drop referenced group",
        vec![policy_change::Change::SetRoleConfiguration(RoleConfiguration::default())],
    );
    assert_eq!(
        policy.preview(authenticate(drop_group, &admin.token, true)).await.unwrap_err().code(),
        Code::InvalidArgument
    );
    server.abort();
}

#[cfg(feature = "worker")]
fn verify_worker_checkpoint(snapshot: &Snapshot) {
    // A is occupied by a fixed meeting, C is unauthorized, and -03 stays absent.
    let job = SolveJob {
        prepared: snapshot
            .leaves
            .iter()
            .filter(|leaf| {
                let kind = leaf.path.as_ref().unwrap().keys[0].as_slice();
                kind.starts_with(b"prepared_")
                    || matches!(kind, b"term" | b"room" | b"slot" | b"placement" | b"assignment")
            })
            .cloned()
            .collect(),
        movable: vec!["CS 1010-02.1".into()],
        allowed_rooms: vec!["A".into(), "B".into()],
        settings: Some(SolveSettings {
            engine: "sat".into(),
            memory_bytes: 1 << 30,
            seconds: 10,
            stop_after_priority: Some(0),
            ..Default::default()
        }),
        ..Default::default()
    };
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path();
    fs::write(path.join("job"), job.encode_to_vec()).unwrap();
    let status = Command::new(env!("CARGO_BIN_EXE_marmot-solve")).arg("__solve_job").arg(path).status().unwrap();
    assert!(status.success());
    let checkpoint = SolveStatus::decode(fs::read(path.join("checkpoint")).unwrap().as_slice()).unwrap();
    assert_eq!(checkpoint.completed_priority, Some(0));
    assert_eq!(
        checkpoint.candidate.unwrap().edits,
        [ProposedPlacement { section: "CS 1010-02.1".into(), slot: Some("M0900".into()), room: Some("B".into()) }]
    );
}
