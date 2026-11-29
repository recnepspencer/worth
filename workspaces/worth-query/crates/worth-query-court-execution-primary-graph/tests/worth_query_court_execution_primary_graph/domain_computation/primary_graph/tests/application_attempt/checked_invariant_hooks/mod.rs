//! Leased application hooks keep accounting and refusal at the public door.
pub use worth_query_testkit_execution_primary_graph_application_attempt::domain_computation::primary_graph::tests::fixture::reconstruction_execution::isolated_request_owner;
pub use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::application_attempt::idempotency;
pub use worth_query_execution::facade::domain_computation::advancement_requests_on_this_thread_for_test as reports;
pub use worth_query_execution::facade::domain_computation::bound_advancement_requests_on_this_thread_for_test as bound;
pub use worth_query_execution::facade::domain_computation::place_managed_computations_on_this_thread_for_test as place;
pub use worth_query_execution::facade::application_contribution::WorthQueryAdvancementDenial as Advancement;
pub use worth_query_execution::facade::domain_computation::WorthQueryExecutionPlacementForTest as Placement;
pub use worth_query_execution::facade::application_contribution::WorthQueryManagedComputationResourceDenial as Resource;
pub use worth_query_execution::facade::domain_computation::WorthQueryApplicationCommitDenialKind;
pub use worth_query_execution::facade::domain_computation::WorthQueryApplicationCommitOutcome;
pub use worth_query_execution::facade::domain_computation::WorthQueryProviderSessionControlStopKind as Control;
pub use std::num::NonZeroUsize;
pub use std::time::Duration;
pub use worth_query_admission::facade::authenticated_principal::WorthQueryCancellationSource;
pub use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;

pub use crate::domain_computation::primary_graph::tests::application_attempt::checked_invariant_hooks::schema::HookSchema;

pub use crate::domain_computation::primary_graph::tests::application_attempt::checked_invariant_hooks::accounting_rule::AccountingRule;
pub use crate::domain_computation::primary_graph::tests::application_attempt::checked_invariant_hooks::accounting_rule::Contacts;
pub use crate::domain_computation::primary_graph::tests::application_attempt::checked_invariant_hooks::accounting_rule::EVALUATION_UNITS;
pub use crate::domain_computation::primary_graph::tests::application_attempt::checked_invariant_hooks::accounting_rule::PREPARATION_UNITS;
pub struct Restore(Placement, Option<worth_foundational::ExecutionBudget>);
impl Drop for Restore {
    fn drop(&mut self) {
        place(self.0);
        bound(self.1);
    }
}
pub struct Case {
    pub outcome: WorthQueryApplicationCommitOutcome,
    pub opening: Result<(), Advancement>,
    pub work: Option<u64>,
    pub contacts: [usize; 4],
    pub publications: usize,
    pub native_head_unchanged: bool,
}

pub fn run_case(
    checked: bool,
    work: bool,
    ceiling: Option<u64>,
    cancel_in_preparation: bool,
) -> Case {
    let _observation =
        worth_query_execution::facade::domain_computation::WorthQueryExecutionObservation::install_on_this_thread();
    let _restore = Restore(place(Placement::Serial), bound(None));
    let source = WorthQueryCancellationSource::new();
    let contacts = Contacts::default();
    fn install<const CHECKED: bool>(
        contacts: Contacts,
        work: bool,
        cancellation: Option<WorthQueryCancellationSource>,
    ) -> world::World {
        world::install(AccountingRule::<CHECKED> {
            contacts,
            work,
            cancellation,
        })
    }
    let cancellation = cancel_in_preparation.then(|| source.clone());
    let world = if checked {
        install::<true>(contacts.clone(), work, cancellation)
    } else {
        install::<false>(contacts.clone(), work, cancellation)
    };
    let scope = WorthQueryRequestScope::new(
        Some(std::time::Instant::now() + Duration::from_secs(60)),
        source.token(),
        worth_query_admission::facade::authenticated_principal::WorthQueryAdmissionClock::system(),
    );
    let program = crate::domain_computation::primary_graph::tests::application_attempt::checked_invariant_hooks::program::prepare(&world, &scope);
    let core = world.application.runtime_for_test();
    let before_native = core
        .product_runtime_for_test()
        .source_for_test()
        .observe_branch_basis(core.relational_branch_identity_for_test())
        .unwrap()
        .0;
    // Installation completes before the rule control targets this commit.
    contacts
        .armed
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let before = contacts.snapshot();
    reports();
    place(Placement::Leased(
        NonZeroUsize::new(if checked { 1 } else { 2 }).unwrap(),
    ));
    bound(
        ceiling.map(|work| {
            worth_foundational::ExecutionBudget::new(NonZeroUsize::MIN, None, Some(work))
        }),
    );
    let mut outcome = None;
    let opening = world
        .application
        .with_application_advancement(&scope, |phase| {
            outcome = Some(
                world
                    .application
                    .compare_and_commit_application_in_advancement(
                        &phase,
                        program,
                        idempotency(198, 198),
                        worth_execution::ExecutionAllocationPolicy::SystemAllocation,
                    ),
            );
        });
    let requests = reports();
    assert_eq!(
        requests.len(),
        1,
        "the installed caller funds the whole attempt"
    );

    let work = requests[0]
        .as_ref()
        .ok()
        .map(|report| report.charged_work());
    let after = contacts.snapshot();
    let after_native = core
        .product_runtime_for_test()
        .source_for_test()
        .observe_branch_basis(core.relational_branch_identity_for_test())
        .unwrap()
        .0;
    Case {
        outcome: outcome.expect("the public commit door ran"),
        opening,
        work,
        contacts: std::array::from_fn(|index| after[index] - before[index]),
        publications: (*core.primary_provider_for_test())
            .published_application_commit_count_for_test(),
        native_head_unchanged: after_native == before_native,
    }
}

#[test]
fn checked_application_rule_charges_its_exact_work_and_refuses_one_unit_short() {
    let _isolation = isolated_request_owner();
    // The zero-body control has the same schema, plan, scope and installation.
    // Its owner work is an independent baseline; the authored visit counts,
    // rather than a measured total from the paid rule, define the exact limit.
    let control = run_case(true, false, None, false);
    assert!(matches!(
        control.outcome,
        WorthQueryApplicationCommitOutcome::Committed(_)
    ));
    assert_eq!(control.opening, Ok(()));
    assert_eq!(control.contacts, [0, 1, 1, 0]);
    let authored_work = PREPARATION_UNITS + EVALUATION_UNITS;
    let exact_ceiling = control.work.unwrap() + authored_work;
    let exact = run_case(true, true, Some(exact_ceiling), false);
    assert!(
        matches!(
            exact.outcome,
            WorthQueryApplicationCommitOutcome::Committed(_)
        ),
        "{:?}",
        exact.outcome
    );
    assert_eq!(exact.opening, Ok(()));
    assert_eq!(exact.work, Some(exact_ceiling));
    assert_eq!(exact.contacts, [0, 1, 1, authored_work as usize]);
    assert_eq!(exact.publications, 1);
    assert!(!exact.native_head_unchanged);
    let short = run_case(true, true, Some(exact_ceiling - 1), false);
    let WorthQueryApplicationCommitOutcome::Denied(denial) = short.outcome else {
        panic!(
            "one-unit-short work ceiling must refuse before any Native effect: {:?}",
            short.outcome
        );
    };
    assert!(
        matches!(
            denial.kind(),
            WorthQueryApplicationCommitDenialKind::ExecutionResource {
                denial: Resource::WorkExhausted,
                ..
            }
        ),
        "{:?}",
        denial.kind()
    );
    assert!(
        short.native_head_unchanged,
        "one-unit-short work stop must leave Native head unchanged"
    );
    assert_eq!(short.publications, 0);
    assert_eq!(short.contacts[0], 0);
}

#[test]
fn checked_application_rule_keeps_cancellation_raised_in_preparation() {
    let _isolation = isolated_request_owner();
    let cancelled = run_case(true, true, None, true);
    let WorthQueryApplicationCommitOutcome::Denied(denial) = cancelled.outcome else {
        panic!(
            "cancellation inside the checked hook must reach the commit door: {:?}",
            cancelled.outcome
        );
    };
    assert_eq!(
        denial.execution_denial_cause(),
        Some(Err(Control::Cancelled))
    );
    assert_eq!(cancelled.contacts, [0, 1, 0, 0]);
    assert_eq!(cancelled.publications, 0);
}

#[test]
fn undeclared_application_rule_is_refused_before_any_rule_work() {
    let _isolation = isolated_request_owner();
    let unchecked = run_case(false, true, None, false);
    let WorthQueryApplicationCommitOutcome::Denied(denial) = unchecked.outcome else {
        panic!(
            "the multiworker request must refuse the undeclared rule: {:?}",
            unchecked.outcome
        );
    };
    assert_eq!(
        denial.kind(),
        WorthQueryApplicationCommitDenialKind::ExecutionUncheckedCustomKernel {
            partition_identity: None,
        }
    );
    assert_eq!(unchecked.contacts, [0, 0, 0, 0]);
    assert_eq!(unchecked.publications, 0);
}

#[path = "accounting_rule/mod.rs"]
pub mod accounting_rule;
#[path = "program/mod.rs"]
pub mod program;
#[path = "schema/mod.rs"]
pub mod schema;
#[path = "world/mod.rs"]
pub mod world;
