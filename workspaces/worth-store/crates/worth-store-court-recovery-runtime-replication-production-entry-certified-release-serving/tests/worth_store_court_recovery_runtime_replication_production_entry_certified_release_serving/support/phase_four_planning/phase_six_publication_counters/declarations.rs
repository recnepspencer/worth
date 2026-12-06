pub(crate) use {
    worth_store::physical_runtime::certification::MediaFaultDirective,
    worth_store::physical_runtime::certification::MediaOperationRole,
};
pub(crate) use {
    worth_store::physical_runtime::PhysicalRecoveryPublicationCommandIndeterminate,
    worth_store::physical_runtime::PhysicalRecoveryPublicationCommandStage,
    worth_store::physical_runtime::PhysicalRecoveryPublicationSettlementFailure,
};
pub(crate) use {
    worth_store_recovery_runtime::PhysicalRecoveryOutcome,
    worth_store_recovery_runtime::PhysicalRecoveryPublicationIndeterminate,
    worth_store_recovery_runtime::PhysicalRecoveryPublicationSettlement,
};

pub(crate) fn publication_fault_outcome(
    label: &str,
    role: MediaOperationRole,
    occurrence: u64,
    directive: MediaFaultDirective,
) -> PhysicalRecoveryPublicationIndeterminate {
    let retained_root = crate::phase_four_planning::prepare_ordinary_recovery_root(label);
    let (selected, activation) =
        crate::phase_four_planning::publication_faults::selected_with_publication_fault(
            retained_root.path(),
            role,
            occurrence,
            directive,
        );
    let staged = selected.plan().unwrap().stage().unwrap();
    activation.arm().unwrap();
    let Err(worth_store_recovery_runtime::PhysicalRecoveryOutcome::PublicationIndeterminate(
        outcome,
    )) = staged.publish()
    else {
        panic!("the activated publication fault must retain indeterminate evidence")
    };
    *outcome
}

pub(crate) fn assert_prefix(
    outcome: &PhysicalRecoveryPublicationIndeterminate,
    candidates: u64,
    materializations: u64,
    synchronizations: u64,
    root_protocol: u64,
) {
    let counters = outcome.counters();
    assert_eq!(counters.candidate_artifacts_settled, candidates);
    assert_eq!(
        counters.candidate_materializations_performed,
        materializations
    );
    assert_eq!(
        counters.candidate_synchronizations_performed,
        synchronizations
    );
    assert_eq!(counters.root_protocol_replacements_performed, root_protocol);
}
