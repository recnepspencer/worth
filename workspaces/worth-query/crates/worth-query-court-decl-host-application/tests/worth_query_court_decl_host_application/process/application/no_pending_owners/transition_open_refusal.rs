//! A positioned durable World open retains its actual pre-owner refusal.
use super::*;
use worth_foundational::facade::HomeProgramTransitionStepAssociation;
use worth_relational::facade::{
    indexes::DerivedIndexMaintenanceBudget, mvcc::RelationalCallerAssociation,
    runtime::RelationalHomeProgramStepContracts,
};

#[test]
fn a_durable_open_retains_the_actual_owner_refusal_before_any_native_effect() {
    use worth_runtime_world::facade::{
        NoEffectCause, RuntimeWorldCancellationSource, WorldDurablePublicationOutcome,
    };
    let directory = tempfile::tempdir().unwrap();
    let request = crate::workload::serial_request();
    let execution = ExecutionRequest::serial(&request);
    let mut fixture = transition_opening::open_transition(directory.path(), &execution);
    let contracts = transition_open_original::contracts(&fixture, &execution, Default::default());
    let (grant, opened) =
        transition_open_original::original_open(&mut fixture, &contracts, &execution);
    let expected = opened.expected_head().clone();
    let association =
        RelationalCallerAssociation::from_bytes(opened.caller_association_bytes()).unwrap();
    let native = fixture.home.relational().runtime();
    let mut transaction = native
        .begin_home_program_step(
            &execution,
            expected.basis().relational_basis(),
            RelationalHomeProgramStepContracts::Target {
                contracts: &contracts,
                transition: None,
            },
            grant.plan(),
            HomeProgramTransitionStepAssociation::from_recorded(grant.plan().identity(), 0),
            grant.original(),
            &association,
            grant.admission(),
            DerivedIndexMaintenanceBudget {
                maximum_work_units: None,
                maximum_cold_record_slots: None,
                maximum_derived_rows: None,
            },
        )
        .unwrap();
    transaction
        .push_batch(crate::batches::create(0), execution.allocation_policy())
        .unwrap();
    let proposal = transaction.validate(&execution, native).unwrap();
    let prepared = opened.prepare_native(native, &execution, proposal).unwrap();
    let cancellation = RuntimeWorldCancellationSource::new();
    cancellation.cancel();
    let outcome = fixture
        .home
        .world()
        .publication_port()
        .execute_durable_without_signal(execution, prepared, &cancellation.token());
    let WorldDurablePublicationOutcome::ProductUnpublished(retained) = outcome else {
        panic!("the actual durable open must retain its custody: {outcome:?}")
    };
    assert_eq!(
        retained.before_effect_refusal(),
        Some(NoEffectCause::CancelledBeforeEffect)
    );
    assert_eq!(retained.owner_effect_count(), 0);
    assert_eq!(
        fixture
            .home
            .world()
            .observation_port()
            .observe_root_product_branch()
            .unwrap(),
        expected
    );
    assert!(fixture
        .home
        .physical_serving_for_test()
        .ordered_journal(
            OrderedJournalName::new(
                worth_store_ordered_journal::facade::RELATIONAL_CANONICAL_COMMITS
            )
            .unwrap()
        )
        .unwrap()
        .head()
        .unwrap()
        .is_none());
    assert!(retained
        .next_actions()
        .contains(&worth_runtime_world::facade::ProductUnpublishedNextAction::ReopenRequired));
    // The World open is durable; dropping this observation is not rollback.
    drop(retained);
    drop(expected);
    drop(fixture);
}
