use std::{error::Error, sync::Arc};

use worth_execution::report::{DenialClass, DiagnosticDetail, Disposition, ReportProjection};
use worth_execution::{MapKernelStop, WorkCeilingDenial};
use worth_relational::facade::{
    durability::RelationalCanonicalCommitArtifactEncodeDenial, mvcc::RelationalPublicationDenial,
    transactions::RelationalExecutionDenialCause,
};
use worth_runtime_bridge::facade::{
    BridgeAuthoredSectionDenial, BridgeDurableDefinitionPublicationDenial,
};
use worth_runtime_world::facade::{
    NoEffectCause, RuntimeWorldAuthoredSignalAttachmentDenial, WorldSignalLegDenial,
};
use worth_signal::facade::{
    branch::SignalBranchAdvanceDenial, durability::SignalDurableAdvanceDenial, SignalError,
};

#[test]
fn a_cancelled_relational_encoding_keeps_its_request_posture_and_chain() {
    let request = WorkCeilingDenial::Stopped(MapKernelStop::Cancelled);
    let denial = NoEffectCause::RelationalDenied(Arc::new(
        RelationalPublicationDenial::CanonicalArtifactEncoding(
            RelationalCanonicalCommitArtifactEncodeDenial::Request(request.into()),
        ),
    ));

    let publication = denial.source().unwrap();
    assert!(publication.is::<RelationalPublicationDenial>());
    let codec = publication.source().unwrap();
    assert!(codec.is::<RelationalCanonicalCommitArtifactEncodeDenial>());
    let execution = codec.source().unwrap();
    assert_eq!(
        execution.downcast_ref::<RelationalExecutionDenialCause>(),
        Some(&RelationalExecutionDenialCause::Cancelled),
    );
    let report = denial.to_operator_report(DiagnosticDetail::Redacted);
    assert_eq!(report.denial_class(), DenialClass::Cancelled);
    assert_eq!(report.disposition(), Disposition::Final);
}

#[test]
fn a_signal_mutation_failure_exposes_the_original_typed_error() {
    let error = SignalError::invalid_input("private input detail");
    let denial = RuntimeWorldAuthoredSignalAttachmentDenial::Signal(Box::new(
        SignalDurableAdvanceDenial::Mutation(SignalBranchAdvanceDenial::MutationFailedNoMovement {
            error: error.clone(),
        }),
    ));

    assert_eq!(
        denial.source().unwrap().downcast_ref::<SignalError>(),
        Some(&error)
    );
    let report = denial.to_operator_report(DiagnosticDetail::Standard);
    assert_eq!(report.denial_class(), DenialClass::InvalidInput);
    assert_eq!(report.disposition(), Disposition::CorrectInput);
    assert!(!report.to_canonical_json().contains("private input detail"));
}

#[test]
fn a_bridge_section_deadline_exposes_the_original_execution_request() {
    let request = WorkCeilingDenial::Stopped(MapKernelStop::DeadlineElapsed);
    let denial =
        WorldSignalLegDenial::Bridge(Box::new(BridgeDurableDefinitionPublicationDenial::Section(
            Box::new(BridgeAuthoredSectionDenial::Request(request)),
        )));

    assert_eq!(
        denial.source().unwrap().downcast_ref::<WorkCeilingDenial>(),
        Some(&request)
    );
    let report = denial.to_operator_report(DiagnosticDetail::Redacted);
    assert_eq!(report.denial_class(), DenialClass::DeadlineElapsed);
    assert_eq!(report.disposition(), Disposition::Final);
}
