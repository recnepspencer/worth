//! Fast integration courts.
#[allow(unused_imports)]
use {
    worth_relational::facade::mvcc::RelationalTransactionIntent,
    worth_runtime_world::facade::CompositeComponentIntent,
    worth_runtime_world::facade::CompositePublicationIntent,
    worth_runtime_world::facade::ProductBranchCreationIntent,
    worth_runtime_world::facade::ProductBranchCreationPlans,
    worth_runtime_world::facade::ProductBranchName,
    worth_runtime_world::facade::RelationalBranchCreationPlan,
    worth_runtime_world::facade::RuntimeWorldBranchBudgetInstallation,
    worth_runtime_world::facade::RuntimeWorldBudgetDenial,
    worth_runtime_world::facade::RuntimeWorldBudgetInstallation,
    worth_runtime_world::facade::RuntimeWorldBudgets,
    worth_runtime_world::facade::RuntimeWorldCancellationSource,
    worth_runtime_world::facade::RuntimeWorldClock,
    worth_runtime_world::facade::RuntimeWorldCustodyBudgetInstallation,
    worth_runtime_world::facade::RuntimeWorldHistoryBudgetInstallation,
    worth_runtime_world::facade::RuntimeWorldObservationBudgetInstallation,
    worth_runtime_world::facade::RuntimeWorldPublicationBudgetInstallation,
    worth_runtime_world::facade::RuntimeWorldRecoveryBudgetInstallation,
    worth_runtime_world::facade::RuntimeWorldRetentionBudgetInstallation,
    worth_runtime_world::facade::SignalBranchCreationPlan,
};

#[test]
fn installed_budgets_are_nonzero_and_cover_every_runtime_world_population() {
    let budgets =
        worth_runtime_world::facade::RuntimeWorldBudgets::install(RuntimeWorldBudgetInstallation {
            branches: RuntimeWorldBranchBudgetInstallation {
                live_product_branches: 1,
            },
            history: RuntimeWorldHistoryBudgetInstallation {
                retained_composite_commits: 2,
                history_metadata_bytes: 3,
            },
            observations: RuntimeWorldObservationBudgetInstallation {
                active_observations: 4,
            },
            publication: RuntimeWorldPublicationBudgetInstallation {
                active_publication_attempts: 5,
            },
            recovery: RuntimeWorldRecoveryBudgetInstallation {
                retained_product_unpublished_records: 6,
                retained_partial_metadata_bytes: 7,
            },
            retention: RuntimeWorldRetentionBudgetInstallation {
                unique_exact_component_pins: 8,
                in_flight_pin_acquisition_reservations: 9,
            },
            custody: RuntimeWorldCustodyBudgetInstallation {
                owner_created_component_custody_records: 10,
            },
        })
        .expect("all installed limits are nonzero");

    assert_eq!(budgets.live_product_branches().get(), Some(1));
    assert_eq!(budgets.retained_composite_commits().get(), Some(2));
    assert_eq!(budgets.history_metadata_bytes().get(), Some(3));
    assert_eq!(budgets.active_observations().get(), Some(4));
    assert_eq!(budgets.active_publication_attempts().get(), Some(5));
    assert_eq!(
        budgets.retained_product_unpublished_records().get(),
        Some(6)
    );
    assert_eq!(budgets.retained_partial_metadata_bytes().get(), Some(7));
    assert_eq!(budgets.unique_exact_component_pins().get(), Some(8));
    assert_eq!(
        budgets.in_flight_pin_acquisition_reservations().get(),
        Some(9)
    );
    assert_eq!(
        budgets.owner_created_component_custody_records().get(),
        Some(10)
    );

    let denial =
        worth_runtime_world::facade::RuntimeWorldBudgets::install(RuntimeWorldBudgetInstallation {
            branches: RuntimeWorldBranchBudgetInstallation {
                live_product_branches: 0,
            },
            history: RuntimeWorldHistoryBudgetInstallation {
                retained_composite_commits: 1,
                history_metadata_bytes: 1,
            },
            observations: RuntimeWorldObservationBudgetInstallation {
                active_observations: 1,
            },
            publication: RuntimeWorldPublicationBudgetInstallation {
                active_publication_attempts: 1,
            },
            recovery: RuntimeWorldRecoveryBudgetInstallation {
                retained_product_unpublished_records: 1,
                retained_partial_metadata_bytes: 1,
            },
            retention: RuntimeWorldRetentionBudgetInstallation {
                unique_exact_component_pins: 1,
                in_flight_pin_acquisition_reservations: 1,
            },
            custody: RuntimeWorldCustodyBudgetInstallation {
                owner_created_component_custody_records: 1,
            },
        })
        .expect_err("zero capacity is not an installed bound");
    assert!(matches!(
        denial,
        worth_runtime_world::facade::RuntimeWorldBudgetDenial::ZeroLimit { .. }
    ));
}

/// Creation is a two-by-two matrix of independent per-owner plans, and every
/// fork carries the owner-issued destination it names.
#[test]
fn branch_name_and_per_owner_creation_plans_are_explicit() {
    assert!(worth_runtime_world::facade::ProductBranchName::try_new("main").is_ok());
    assert!(worth_runtime_world::facade::ProductBranchName::try_new("  ").is_err());

    let signal_target = worth_signal::facade::branch::validate_signal_branch_name("signal-child")
        .expect("Signal branch name validates");
    let plans = worth_runtime_world::facade::ProductBranchCreationPlans::new(
        worth_runtime_world::facade::RelationalBranchCreationPlan::ForkExact {
            target: worth_relational::facade::history::BranchId("relational-child".to_owned()),
        },
        worth_runtime_world::facade::SignalBranchCreationPlan::ReuseExact,
    );
    assert!(plans.requires_relational_owner_effect());
    assert!(!plans.requires_signal_owner_effect());
    assert!(!plans.is_exact_reuse());
    assert!(plans.relational().fork_target().is_some());
    assert!(plans.signal().fork_target().is_none());
    assert!(
        worth_runtime_world::facade::ProductBranchCreationPlans::new(
            worth_runtime_world::facade::RelationalBranchCreationPlan::ReuseExact,
            worth_runtime_world::facade::SignalBranchCreationPlan::ForkExact {
                target: signal_target,
            },
        )
        .requires_signal_owner_effect()
    );

    let bootstrap = worth_runtime_world::facade::ProductBranchCreationIntent::named("root")
        .expect("valid root name");
    assert!(bootstrap.plans().is_none());
    let from_source =
        worth_runtime_world::facade::ProductBranchCreationIntent::from_source("child", plans)
            .expect("valid child branch name");
    assert!(from_source.plans().is_some());
}

#[test]
fn component_intent_carries_owner_meaning_without_ambient_currentness() {
    let relational = worth_runtime_world::facade::CompositeComponentIntent::relational_only(
        worth_relational::facade::mvcc::RelationalTransactionIntent::ordinary(),
    );
    assert!(relational.changes_relational());
    assert!(!relational.changes_signal());
    assert!(relational.relational_change().is_some());

    let signal = worth_runtime_world::facade::CompositeComponentIntent::signal_only();
    assert!(!signal.changes_relational());
    assert!(signal.changes_signal());
    assert!(signal.relational_change().is_none());
}

/// A publication declares at construction whether it contacts the Signal
/// owner. The two stages are separate types, so the decision is visible to the
/// compiler rather than re-read from a runtime posture.
#[test]
fn publication_stage_is_declared_at_intent_construction() {
    let without_signal = worth_runtime_world::facade::CompositePublicationIntent::without_signal(
        worth_relational::facade::mvcc::RelationalTransactionIntent::ordinary(),
    );
    assert!(without_signal.component_intent().changes_relational());
    assert!(!without_signal.component_intent().changes_signal());

    let signal_only = worth_runtime_world::facade::CompositePublicationIntent::with_signal(None);
    assert!(!signal_only.component_intent().changes_relational());
    assert!(signal_only.component_intent().changes_signal());

    let both = worth_runtime_world::facade::CompositePublicationIntent::with_signal(Some(
        worth_relational::facade::mvcc::RelationalTransactionIntent::ordinary(),
    ));
    assert!(both.component_intent().changes_relational());
    assert!(both.component_intent().changes_signal());
}

#[test]
fn cancellation_has_a_named_pre_effect_source_and_token() {
    let source = worth_runtime_world::facade::RuntimeWorldCancellationSource::new();
    let token = source.token();
    assert!(!token.is_cancelled());
    source.cancel();
    assert!(token.is_cancelled());
}

#[test]
fn clock_is_explicit_and_only_reports_deadline_time() {
    let time = std::sync::Arc::new(worth_execution::time::ControlledTime::at_unix_secs(0));
    let sampler = std::sync::Arc::new(worth_execution::time::TimeSampler::new(time));
    let clock = worth_runtime_world::facade::RuntimeWorldClock::new(sampler.clone());
    assert_eq!(
        clock.now(),
        worth_runtime_world::facade::RuntimeWorldInstant::from_monotonic(sampler.monotonic()),
    );
}
#[path = "basis_history/mod.rs"]
pub(crate) mod basis_history;
#[path = "bridge/mod.rs"]
pub(crate) mod bridge;
#[path = "court/mod.rs"]
pub(crate) mod court;
#[path = "owned_async/mod.rs"]
pub(crate) mod owned_async;
#[path = "reference/mod.rs"]
pub(crate) mod reference;
#[path = "retention/mod.rs"]
pub(crate) mod retention;

mod home_program_lineage;
