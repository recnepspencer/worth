mod reopen;

use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};
use std::{num::NonZeroUsize, path::Path};

use worth_query_host::{
    facade::admission::authenticated_principal::{
        WorthQueryAdmissionClock, WorthQueryLocalProcessPrincipal,
    },
    facade::WorthQueryHomeCloseOptions,
    Home,
};
use worth_query_testkit_host::facade::host::application_home::{
    self as fixture, balance_query::AccountRead, native_mutation::SetAccountBalance,
    schema::subject_identity, HomeProgram,
};
use worth_store::physical_runtime::certification::{MediaFaultDirective, MediaOperationRole};
use worth_store::physical_runtime::{FilesystemAccessPosture, FilesystemMediaAdmission};
use worth_store_application::ApplicationHomeOpeningControlForTest;

worth_query_decl::facade::worth_query_authentication_method!(LocalMethod);
worth_query_decl::facade::worth_query_authentication_audience!(LocalAudience);

const BACKSTOP: Duration = Duration::from_secs(20);
const ACCOUNT: &str = "account-001";
const PIN_CRASH_LOCATION: &str = "WORTH_MUTATION_PIN_CRASH_LOCATION";
const PIN_CRASH_CUT: &str = "WORTH_MUTATION_PIN_CRASH_CUT";
const PIN_CRASH_BARRIER: &str = "WORTH_MUTATION_PIN_CRASH_BARRIER";

fn open_home(
    path: &Path,
    clock: &WorthQueryAdmissionClock,
    opening: Option<ApplicationHomeOpeningControlForTest>,
) -> Home<HomeProgram> {
    let build =
        worth_query_host::facade::application_installation::ApplicationBuildIdentity::parse(
            "6e6e6e6e-6e6e-4e6e-8e6e-6e6e6e6e6e6e",
        )
        .unwrap();
    let mut config = fixture::config(build, clock);
    if let Some(opening) = opening {
        config = config.with_opening_control_for_test(opening);
    }
    Home::open_directory(path, config).unwrap()
}

fn local_principal() -> WorthQueryLocalProcessPrincipal {
    WorthQueryLocalProcessPrincipal::new(
        subject_identity(),
        LocalAudience,
        LocalMethod,
        Duration::from_secs(600),
    )
    .unwrap()
}

#[test]
fn pinned_home_queries_finish_before_a_waiting_wal_sync() {
    let directory = tempfile::tempdir().unwrap();
    let media =
        FilesystemMediaAdmission::certification(FilesystemAccessPosture::CoordinatedServiceAccount);
    let faults = media.fault_schedule_authority();
    let activation = faults.one_shot_activation();
    let gate = faults.pause_gate();
    let schedule = faults
        .schedule(vec![faults
            .rule(
                MediaOperationRole::SynchronizeFileState,
                1,
                MediaFaultDirective::PauseBefore(gate.clone()),
            )
            .for_next_identified_operation_after_activation(
                activation.clone(),
            )])
        .unwrap();
    let opening = ApplicationHomeOpeningControlForTest::new_for_test(|_| {})
        .with_media_for_test(media.with_fault_schedule(schedule));

    let clock = WorthQueryAdmissionClock::system();
    let home = Arc::new(open_home(directory.path(), &clock, Some(opening)));
    {
        let session = home.local_session(local_principal(), &clock).unwrap();
        let snapshot = &session.pin_snapshot().unwrap();
        let read = || snapshot.query(AccountRead(ACCOUNT.to_owned()));
        assert_eq!(read().unwrap(), [7]);

        activation.arm().unwrap();
        std::thread::scope(|threads| {
            let writer = threads.spawn(|| {
                session.run_with_key(
                    SetAccountBalance {
                        account: ACCOUNT.to_owned(),
                        balance: 41,
                    },
                    &1,
                )
            });
            let end = Instant::now() + BACKSTOP;
            while gate.reached_context().is_none() && !writer.is_finished() && Instant::now() < end
            {
                std::thread::yield_now();
            }
            if gate.reached_context().is_none() {
                gate.release();
                panic!("the Home mutation did not reach WAL synchronization");
            }

            let (done, finished) = mpsc::channel();
            for _ in 0..8 {
                let done = done.clone();
                threads.spawn(move || done.send(read()).unwrap());
            }
            drop(done);
            let mut during_sync = Vec::new();
            while during_sync.len() != 8 {
                match finished.recv_timeout(BACKSTOP) {
                    Ok(result) => during_sync.push(result),
                    Err(_) => break,
                }
            }
            let writer_waited = !writer.is_finished();
            gate.release();

            assert!(writer_waited);
            assert_eq!(
                during_sync.len(),
                8,
                "readers must finish before sync resumes"
            );
            for result in during_sync {
                assert_eq!(result.unwrap(), [7]);
            }
            let _ = writer.join().unwrap().unwrap();
        });
        assert_eq!(read().unwrap(), [7]);
        assert_eq!(
            session.query(AccountRead(ACCOUNT.to_owned())).unwrap(),
            [41]
        );
    }
    let home = Arc::into_inner(home).expect("no readers retain the Home");
    home.close_with(WorthQueryHomeCloseOptions::DEFAULT)
        .unwrap()
        .reclaim();
}

#[test]
fn a_process_killed_across_wal_publication_recovers_the_change_and_its_pin_together() {
    use crate::killed_child::{run_and_kill, ChildEnd};
    use worth_execution::ExecutionRequest;

    for (cut, balance, pin_count) in [("before", 7, 0), ("after", 41, 1)] {
        let root = tempfile::tempdir().unwrap();
        let location = root.path().join("home");
        std::fs::create_dir(&location).unwrap();
        let clock = WorthQueryAdmissionClock::system();
        open_home(&location, &clock, None)
            .close_with(WorthQueryHomeCloseOptions::DEFAULT)
            .unwrap()
            .reclaim();
        let at_barrier = root.path().join("mutation-pin-barrier");
        let end = run_and_kill(
            "process::application::wal_first_commits::group_commit::pinned_home_read::a_process_parked_at_the_pin_publication",
            &[
                (PIN_CRASH_LOCATION, &location),
                (PIN_CRASH_CUT, Path::new(cut)),
                (PIN_CRASH_BARRIER, &at_barrier),
            ],
            &at_barrier,
            &root.path().join("mutation-pin-finished"),
        );
        assert_eq!(end, ChildEnd::KilledAtPark);
        let home = open_home(&location, &clock, None);
        let request = crate::workload::serial_request();
        let execution = ExecutionRequest::serial(&request);
        {
            let session = home.local_session(local_principal(), &clock).unwrap();
            let rows = session.query(AccountRead(ACCOUNT.to_owned())).unwrap();
            let [observed] = rows.as_slice() else {
                panic!("expected one balance after {cut}");
            };
            assert_eq!(*observed, balance, "{cut}");
            let storage = home.storage();
            let pins = storage.frontier_pins().unwrap();
            let page = pins
                .list(&execution, None, NonZeroUsize::new(8).unwrap())
                .unwrap();
            assert_eq!(page.pins().len(), pin_count, "{cut}");
            if let Some(directory) = std::env::var_os("WORTH_MUTATION_PIN_ITF") {
                let trace = serde_json::json!({ "states": [
                    { "event": "start" },
                    { "event": cut, "mutation": *observed == 41, "pin": !page.pins().is_empty() },
                ] });
                std::fs::write(
                    Path::new(&directory).join(format!("{cut}.itf.json")),
                    serde_json::to_vec(&trace).unwrap(),
                )
                .unwrap();
            }
            if let Some(&pin) = page.pins().first() {
                let frontier = pins.read(&execution, pin).unwrap();
                assert!(frontier.native_root().position() > 0);
                assert!(frontier.world_root().position() > 0);
                pins.expire(&execution, pin).unwrap();
            }
        }
        home.close_with(WorthQueryHomeCloseOptions::DEFAULT)
            .unwrap()
            .reclaim();
    }
}

#[test]
fn a_process_parked_at_the_pin_publication() {
    let Some(location) = std::env::var_os(PIN_CRASH_LOCATION) else {
        return;
    };
    let location = std::path::PathBuf::from(location);
    let media =
        FilesystemMediaAdmission::certification(FilesystemAccessPosture::CoordinatedServiceAccount);
    let faults = media.fault_schedule_authority();
    let activation = faults.one_shot_activation();
    let gate = faults.pause_gate();
    let (role, directive) = match std::env::var(PIN_CRASH_CUT).unwrap().as_str() {
        "before" => (
            MediaOperationRole::PositionedWrite,
            MediaFaultDirective::PauseBefore(gate.clone()),
        ),
        "after" => (
            MediaOperationRole::SynchronizeFileState,
            MediaFaultDirective::PauseAfter(gate.clone()),
        ),
        cut => panic!("unexpected WAL cut {cut}"),
    };
    let schedule = faults
        .schedule(vec![faults
            .rule(role, 1, directive)
            .for_next_identified_operation_after_activation(
                activation.clone(),
            )])
        .unwrap();
    let opening = ApplicationHomeOpeningControlForTest::new_for_test(|_| {})
        .with_media_for_test(media.with_fault_schedule(schedule));
    let clock = WorthQueryAdmissionClock::system();
    let home = open_home(&location, &clock, Some(opening));
    let session = home.local_session(local_principal(), &clock).unwrap();
    let at_barrier = std::path::PathBuf::from(std::env::var_os(PIN_CRASH_BARRIER).unwrap());
    std::thread::spawn(move || {
        let deadline = Instant::now() + BACKSTOP;
        while gate.reached_context().is_none() {
            assert!(
                Instant::now() < deadline,
                "the co-commit did not reach its WAL cut"
            );
            std::thread::sleep(Duration::from_millis(1));
        }
        crate::killed_child::announce(&at_barrier, b"paused");
    });
    activation.arm().unwrap();
    let outcome = session.run_and_pin(SetAccountBalance {
        account: ACCOUNT.to_owned(),
        balance: 41,
    });
    panic!("child returned before the WAL cut: {:?}", outcome.err());
}
