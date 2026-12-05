use worth_query_host::{
    facade::{
        admission::authenticated_principal::WorthQueryAdmissionClock, WorthQueryHomeCloseOptions,
    },
    Home,
};

use super::program::{self, AREA, BODY_IDS, DISABLED_OWNER, OWNERS};
use super::readings::{Display, Probe};
use super::schema::{Edit, Verb};
use super::BodyProgram;

fn directory_home(path: &std::path::Path, clock: &WorthQueryAdmissionClock) -> Home<BodyProgram> {
    Home::open_directory(path, program::config(clock, &Probe::default(), false)).unwrap()
}

#[test]
fn a_mutation_returns_its_exact_pinned_revision_after_the_head_advances() {
    let clock = WorthQueryAdmissionClock::system();
    let home = Home::<BodyProgram>::open_memory(program::config(&clock, &Probe::default(), false))
        .unwrap();
    let body = BODY_IDS[0];
    {
        let session = home
            .local_session(program::local(OWNERS[0]), &clock)
            .unwrap();
        let (written, pinned) = session
            .run_and_pin(Edit {
                body,
                verb: Verb::Resize(71),
            })
            .unwrap();
        assert_eq!(pinned.selected_commit(), written.revision());
        drop(written);

        let later = session
            .run(Edit {
                body,
                verb: Verb::Resize(89),
            })
            .unwrap();
        assert_ne!(later.revision(), pinned.selected_commit());
        assert_eq!(*pinned.read::<Display>(&body, &1).unwrap(), 71 + AREA);
        assert_eq!(*session.read::<Display>(&body, &1).unwrap(), 89 + AREA);
    }
    home.close_with(WorthQueryHomeCloseOptions::DEFAULT)
        .unwrap()
        .reclaim();
}

#[test]
fn a_refused_mutation_leaves_the_head_and_its_close_custody_unchanged() {
    let directory = crate::test_directory::TestDirectory::new("refused-mutation-pin");
    let clock = WorthQueryAdmissionClock::system();
    for path in [None, Some(directory.path())] {
        let home = match path {
            Some(path) => directory_home(path, &clock),
            None => {
                Home::<BodyProgram>::open_memory(program::config(&clock, &Probe::default(), false))
                    .unwrap()
            }
        };
        {
            let admin = home
                .local_session(program::local(OWNERS[0]), &clock)
                .unwrap();
            let disabled = home
                .local_session(program::local(DISABLED_OWNER), &clock)
                .unwrap();
            let before = admin.pin_snapshot().unwrap();
            let denied = disabled.run_and_pin(Edit {
                body: BODY_IDS[0],
                verb: Verb::Resize(71),
            });
            use worth_query_host::facade::{
                application_entry::WorthQueryApplicationRequestMutationDenial,
                WorthQuerySessionRunAndPinDenial, WorthQuerySessionRunDenial,
            };
            assert!(matches!(
                &denied,
                Err(WorthQuerySessionRunAndPinDenial::Mutation(
                    WorthQuerySessionRunDenial::Request(request_denial)
                )) if matches!(request_denial.as_ref(), WorthQueryApplicationRequestMutationDenial::PrincipalResolution(_))
            ));
            assert_eq!(
                admin.pin_snapshot().unwrap().selected_commit(),
                before.selected_commit()
            );
            assert_eq!(*admin.read::<Display>(&BODY_IDS[0], &1).unwrap(), AREA * 2);
        }
        assert!(frontier_ids(&home).is_empty());
        home.close_with(WorthQueryHomeCloseOptions::DEFAULT)
            .unwrap()
            .reclaim();
    }
}

#[test]
fn an_unavailable_publication_leaves_no_change_or_frontier() {
    use worth_query_host::facade::{
        primary_graph::{WorthQueryApplicationUncommitted, WorthQueryProductPreparationRefusal},
        WorthQuerySessionRunAndPinDenial, WorthQuerySessionRunDenial,
    };
    let directory = crate::test_directory::TestDirectory::new("unavailable-mutation-pin");
    let clock = WorthQueryAdmissionClock::system();
    let home = directory_home(directory.path(), &clock);
    {
        let session = home
            .local_session(program::local(OWNERS[0]), &clock)
            .unwrap();
        let body = BODY_IDS[0];
        let before = session.pin_snapshot().unwrap();
        home.storage().set_journal_coalescing(false);
        let denied = session.run_and_pin(Edit {
            body,
            verb: Verb::Resize(71),
        });
        let Err(WorthQuerySessionRunAndPinDenial::Mutation(
            WorthQuerySessionRunDenial::Uncommitted(uncommitted),
        )) = denied
        else {
            panic!(
                "expected pre-effect publication refusal, got {:?}",
                denied.err()
            );
        };
        let WorthQueryApplicationUncommitted::ProductPreparationRefused(refused) = *uncommitted
        else {
            panic!(
                "expected pre-effect publication refusal, got {:?}",
                uncommitted
            );
        };
        assert!(matches!(
            refused.reason(),
            WorthQueryProductPreparationRefusal::World(_)
        ));
        assert_eq!(
            session.pin_snapshot().unwrap().selected_commit(),
            before.selected_commit()
        );
        assert_eq!(*session.read::<Display>(&body, &1).unwrap(), AREA * 2);
    }
    assert!(frontier_ids(&home).is_empty());
    home.close_with(WorthQueryHomeCloseOptions::DEFAULT)
        .unwrap()
        .reclaim();
}

fn request() -> worth_execution::SerialRequest {
    worth_execution::SerialRequest::from_memory(
        worth_execution::SerialMemoryBudget::new(Some(64 << 20)),
        worth_execution::CancellationSource::new().token(),
        None,
    )
}

fn frontier_ids(home: &Home<BodyProgram>) -> Vec<worth_query_host::facade::storage::PinId> {
    let request = request();
    home.storage()
        .frontier_pins()
        .unwrap()
        .list(
            &worth_execution::ExecutionRequest::serial(&request),
            None,
            8.try_into().unwrap(),
        )
        .unwrap()
        .pins()
        .to_vec()
}

#[test]
fn a_committed_frontier_stays_readable_during_reclamation_and_drains_before_close() {
    use worth_query_host::facade::{storage::PhysicalReclaimBudget, DEFAULT_HOST_EXECUTION_POLICY};

    let directory = crate::test_directory::TestDirectory::new("performed-frontier");
    let clock = WorthQueryAdmissionClock::system();
    let home = directory_home(directory.path(), &clock);
    let session = home
        .local_session(program::local(OWNERS[0]), &clock)
        .unwrap()
        .into_owned();
    let body = BODY_IDS[0];
    let (written, pin) = session
        .run_and_pin(Edit {
            body,
            verb: Verb::Resize(71),
        })
        .unwrap();
    let pin_id = pin
        .frontier_pin_id()
        .expect("a Directory mutation owns a durable frontier");
    assert_eq!(pin.selected_commit(), written.revision());
    drop(written);
    assert_eq!(frontier_ids(&home), [pin_id]);
    let request = request();
    let execution = worth_execution::ExecutionRequest::serial(&request);
    let read_frontier = |home: &Home<BodyProgram>| {
        home.storage()
            .frontier_pins()
            .unwrap()
            .read(&execution, pin_id)
            .unwrap()
    };
    let manifest = read_frontier(&home);
    for size in 89..93 {
        session
            .try_with_session(|session| {
                session.run(Edit {
                    body,
                    verb: Verb::Resize(size),
                })
            })
            .unwrap();
    }
    let budget = PhysicalReclaimBudget::new(64, 64 << 20);
    let reclaimed = home
        .storage()
        .reclaim_within_budget(&execution, budget)
        .unwrap()
        .unwrap();
    assert!(reclaimed.retired_artifacts > 0, "{reclaimed:?}");
    assert_eq!(*pin.read::<Display>(&body, &1).unwrap(), 71 + AREA);
    assert_eq!(read_frontier(&home), manifest);

    let home = home
        .close_with(WorthQueryHomeCloseOptions::DEFAULT)
        .err()
        .expect("the returned commit pin holds the Home open")
        .resume()
        .unwrap();
    assert_eq!(*pin.read::<Display>(&body, &1).unwrap(), 71 + AREA);
    drop(pin);
    assert!(frontier_ids(&home).is_empty());
    home.checkpoint(DEFAULT_HOST_EXECUTION_POLICY).unwrap();
    home.storage()
        .reclaim_within_budget(&execution, budget)
        .unwrap();
    home.close_with(WorthQueryHomeCloseOptions::DEFAULT)
        .unwrap()
        .reclaim();

    let reopened = directory_home(directory.path(), &clock);
    assert!(frontier_ids(&reopened).is_empty());
    {
        let session = reopened
            .local_session(program::local(OWNERS[0]), &clock)
            .unwrap();
        assert_eq!(*session.read::<Display>(&body, &1).unwrap(), 92 + AREA);
    }
    reopened
        .close_with(WorthQueryHomeCloseOptions::DEFAULT)
        .unwrap()
        .reclaim();
}
