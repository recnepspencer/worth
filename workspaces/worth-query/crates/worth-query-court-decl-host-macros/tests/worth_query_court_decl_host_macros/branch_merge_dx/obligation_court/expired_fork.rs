//! Owner-authorized settlement of cold originals after lease expiry.
use super::*;
use worth_query_host::facade::forks::{BranchLease, Sandboxed};
use worth_query_host::facade::{
    primary_graph::WorthQueryRuntimeClock, runtime::time::ControlledTime,
};

#[test]
fn the_forker_can_settle_reopened_originals_after_the_reader_lease_ends() {
    use std::{sync::Arc, time::Duration};
    let path = home_path("obligation-expired-fork");
    let clock = WorthQueryAdmissionClock::system();
    let time = Arc::new(ControlledTime::at_unix_secs(1_800_000_000));
    let open = || {
        let config = program::config::<StockProgram>(&clock, 0).with_authorization_time_source(
            WorthQueryRuntimeClock::from(Arc::clone(&time)).with_admission_clock(clock.clone()),
        );
        worth_query_host::facade::WorthQueryApplicationHome::open_directory(&path, config)
            .expect("the Directory Home opens")
    };
    let ([unexecuted, completed, stopped], main) = {
        let home = open();
        let owner = program::principal(&home, &clock, "owner");
        let session = home.session(owner.clone());
        let main = session.branch();
        let scope = session.fresh_scope();
        let branches = session.branches();
        let fork = branches
            .fork_environment(ForkSpec::sandbox("leased").lease(BranchLease::hours(1)))
            .unwrap();
        let originals = {
            use worth_query_host::facade::application_entry::WorthQuerySourceOnlyAdvance;
            let inside = fork.session(&owner, &scope).unwrap();
            let request = inside.request(&scope);
            let retain = |key, intent| {
                request
                    .mutate(intent)
                    .without_source()
                    .idempotency_owned(key)
                    .map_err(|(_, _, cause)| cause)
                    .unwrap()
                    .retain_durable_operation::<StockProgram, EditStockAction>(
                        &request,
                        home.runtime(),
                    )
                    .map_err(|(_, cause)| cause)
                    .unwrap()
            };
            let unexecuted = retain(120, edit_intent())
                .handoff_for_reopen(&request)
                .map_err(|(_, cause)| cause)
                .unwrap()
                .0
                .identity();
            let operation = retain(121, edit_intent());
            let identity = operation.original_identity().unwrap();
            let duplicate = WorthQueryOriginalOperation::readmit_native::<
                _,
                EditStock,
                StockProgram,
                EditStockAction,
            >(
                identity,
                &request,
                home.runtime(),
                worth_foundational::facade::ValueDecodeBounds::new(16384, 2048, 256, 64),
            )
            .unwrap()
            .retain_operation::<StockProgram, EditStockAction>(home.runtime())
            .map_err(|(_, cause)| cause)
            .unwrap();
            let WorthQuerySourceOnlyAdvance::Completed(completed) = operation.advance(&request)
            else {
                panic!("the second original commits before lease expiry");
            };
            let duplicate = match duplicate.advance(&request) {
                WorthQuerySourceOnlyAdvance::Refused {
                    operation,
                    denial: worth_query_host::facade::application_entry::WorthQuerySourceOnlyDenial::Original(_),
                } => operation,
                _ => panic!("a second owner cannot start the original"),
            };
            let completed = completed
                .handoff_for_reopen(&request)
                .map_err(|(_, cause)| cause)
                .unwrap()
                .0
                .identity();
            assert!(duplicate.close_unexecuted(&request).is_err());
            let WorthQuerySourceOnlyAdvance::Terminal(mut terminal) = retain(
                122,
                EditStock {
                    edit: Edit::Retitle(String::new()),
                    ..edit_intent()
                },
            )
            .advance(&request) else {
                panic!("an empty title is refused by the handler");
            };
            assert!(matches!(
                terminal.native_outcome(),
                Some(worth_query_host::facade::application_entry::WorthQueryApplicationMutationOutcome::DomainDenied(_))
            ));
            let stopped = terminal.original_identity().unwrap();
            terminal.release_cleanup(&request).unwrap();
            [unexecuted, completed, stopped]
        };
        time.advance(Duration::from_secs(3_601));
        let maintenance = branches.maintain_forks().unwrap();
        assert_eq!(
            (
                maintenance.leases_ended,
                maintenance.draining,
                maintenance.released
            ),
            (1, 1, 0)
        );
        assert!(matches!(
            fork.session(&owner, &scope),
            Err(ForkDenial::ForkExpired)
        ));
        drop(fork);
        home.close_with(WorthQueryHomeCloseOptions::DEFAULT)
            .expect("the Home closes");
        (originals, main.occurrence_ordinal())
    };

    let home = open();
    let counsel = home.session(program::principal(&home, &clock, "counsel"));
    assert!(matches!(
        counsel
            .branches()
            .withdraw_expired_fork_original("leased", unexecuted),
        Err(ForkDenial::NotForker)
    ));
    let session = home.session(program::principal(&home, &clock, "owner"));
    let branches = session.branches();
    assert_eq!(session.branch().occurrence_ordinal(), main);
    assert!(matches!(
        branches.open_fork::<Sandboxed>("leased"),
        Err(ForkDenial::ForkExpired)
    ));
    branches
        .withdraw_expired_fork_original("leased", unexecuted)
        .unwrap();
    assert_eq!(branches.maintain_forks().unwrap().draining, 1);
    let bounds = worth_foundational::facade::ValueDecodeBounds::new(16384, 2048, 256, 64);
    branches
        .with_expired_fork_original("leased", completed, |settlement| {
            use worth_query_host::facade::application_entry::{
                WorthQueryCompletedSourceOperation, WorthQuerySourceOnlyOperation,
            };
            use worth_query_host::facade::forks::WorthQueryExpiredForkOriginalAdvance;
            let readmitted = settlement
                .readmit::<EditStock, StockProgram, EditStockAction>(home.runtime(), bounds)
                .unwrap();
            let operation = readmitted
                .retain_operation::<StockProgram, EditStockAction>(home.runtime())
                .map_err(|(_, cause)| cause)
                .unwrap();
            let WorthQueryExpiredForkOriginalAdvance::Settled(operation) =
                WorthQuerySourceOnlyOperation::advance_expired_fork_original(
                    operation,
                    &settlement,
                )
            else {
                panic!("the original's native receipt is recovered");
            };
            let _closed = WorthQueryCompletedSourceOperation::close_expired_fork_original(
                operation,
                &settlement,
            )
            .map_err(|(_, cause)| cause)
            .unwrap();
        })
        .unwrap();
    branches
        .withdraw_expired_fork_original("leased", stopped)
        .unwrap();
    assert_eq!(branches.maintain_forks().unwrap().released, 1);
    assert!(matches!(
        branches.open_fork::<Sandboxed>("leased"),
        Err(ForkDenial::NotFound)
    ));
}
