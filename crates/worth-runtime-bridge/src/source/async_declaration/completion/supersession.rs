use super::super::request_identity::{
    AdmittedBridgeAsyncRequestIdentity, BridgeAsyncRequestTruthViewBasis,
    BridgeAsyncRequestTruthViewBasisKind,
};

use super::{
    BridgeAsyncClassifiedDeniedCompletion, BridgeAsyncCompletionCounters,
    BridgeAsyncCompletionDenialClass, BridgeAsyncCompletionSupersessionClass,
    BridgeAsyncCompletionSupersessionClassificationRequest,
    BridgeAsyncCompletionSupersessionEvidence, BridgeAsyncCompletionSupersessionRejection,
    BridgeAsyncCompletionSupersessionRejectionKind, BridgeAsyncDeniedCompletion,
};

impl BridgeAsyncClassifiedDeniedCompletion {
    pub fn classify(
        request: BridgeAsyncCompletionSupersessionClassificationRequest,
    ) -> Result<Self, BridgeAsyncCompletionSupersessionRejection> {
        validate_request(&request)?;
        let preview_discarded = request.preview_discarded();
        let supersession_class = classify_request(&request, preview_discarded)?;
        let counters = counters_for_class(supersession_class);
        let evidence = BridgeAsyncCompletionSupersessionEvidence::new(
            &request,
            supersession_class,
            preview_discarded,
        );
        Ok(Self::new(
            request.denied_completion().clone(),
            supersession_class,
            evidence,
            counters,
        ))
    }
}

fn validate_request(
    request: &BridgeAsyncCompletionSupersessionClassificationRequest,
) -> Result<(), BridgeAsyncCompletionSupersessionRejection> {
    let denied_completion = request.denied_completion();
    if !matches!(
        denied_completion.denial_class(),
        BridgeAsyncCompletionDenialClass::Superseded
            | BridgeAsyncCompletionDenialClass::StaleDenied
    ) {
        return Err(BridgeAsyncCompletionSupersessionRejection::new(
            BridgeAsyncCompletionSupersessionRejectionKind::DeniedCompletionClassMismatch,
            "bridge async completion supersession classification requires a stale or superseded denied completion",
        ));
    }
    if let Some(displacing) = request.displacing_request_identity() {
        validate_displacing_identity(denied_completion, displacing)?;
    }
    Ok(())
}

fn classify_request(
    request: &BridgeAsyncCompletionSupersessionClassificationRequest,
    preview_discarded: bool,
) -> Result<BridgeAsyncCompletionSupersessionClass, BridgeAsyncCompletionSupersessionRejection> {
    let denied_completion = request.denied_completion();
    let original_basis = denied_completion
        .request_identity()
        .basis_binding()
        .truth_view_basis();
    if preview_discarded {
        return Ok(BridgeAsyncCompletionSupersessionClass::PreviewDiscarded);
    }
    if preview_basis_drifted(original_basis, request.current_truth_view_basis()) {
        return Ok(BridgeAsyncCompletionSupersessionClass::PreviewBasisDrifted);
    }
    if branch_drifted(original_basis, request.current_truth_view_basis()) {
        return Ok(BridgeAsyncCompletionSupersessionClass::BranchDrifted);
    }
    if original_basis.digest() != request.current_truth_view_basis().digest() {
        return Ok(BridgeAsyncCompletionSupersessionClass::TruthBasisSuperseded);
    }
    if request.displacing_request_identity().is_some() {
        return Ok(BridgeAsyncCompletionSupersessionClass::SignalGenerationSuperseded);
    }
    Err(BridgeAsyncCompletionSupersessionRejection::new(
        BridgeAsyncCompletionSupersessionRejectionKind::MissingDisplacingRequestIdentity,
        "supersession classification requires an explicit displacing request identity when truth basis did not drift",
    ))
}

fn validate_displacing_identity(
    denied_completion: &BridgeAsyncDeniedCompletion,
    displacing_request_identity: &AdmittedBridgeAsyncRequestIdentity,
) -> Result<(), BridgeAsyncCompletionSupersessionRejection> {
    let original = denied_completion.request_identity();
    if original.lowered().declaration_identity()
        != displacing_request_identity.lowered().declaration_identity()
        || original.lowered().lowering_identity()
            != displacing_request_identity.lowered().lowering_identity()
    {
        return Err(BridgeAsyncCompletionSupersessionRejection::new(
            BridgeAsyncCompletionSupersessionRejectionKind::DisplacingRequestIdentityMismatch,
            "bridge async completion supersession requires a displacing request identity admitted from the exact same lowered async source",
        ));
    }
    Ok(())
}

fn branch_drifted(
    original: &BridgeAsyncRequestTruthViewBasis,
    current: &BridgeAsyncRequestTruthViewBasis,
) -> bool {
    match (
        original.truth_branch_identity(),
        current.truth_branch_identity(),
    ) {
        (Some(left), Some(right)) => left != right,
        _ => false,
    }
}

fn preview_basis_drifted(
    original: &BridgeAsyncRequestTruthViewBasis,
    current: &BridgeAsyncRequestTruthViewBasis,
) -> bool {
    if original.kind() != BridgeAsyncRequestTruthViewBasisKind::Preview
        || current.kind() != BridgeAsyncRequestTruthViewBasisKind::Preview
    {
        return false;
    }
    original.digest() != current.digest()
}

fn counters_for_class(
    supersession_class: BridgeAsyncCompletionSupersessionClass,
) -> BridgeAsyncCompletionCounters {
    match supersession_class {
        BridgeAsyncCompletionSupersessionClass::TruthBasisSuperseded => {
            BridgeAsyncCompletionCounters::classified_truth_basis_supersession()
        }
        BridgeAsyncCompletionSupersessionClass::BranchDrifted => {
            BridgeAsyncCompletionCounters::classified_branch_drift_supersession()
        }
        BridgeAsyncCompletionSupersessionClass::PreviewBasisDrifted => {
            BridgeAsyncCompletionCounters::classified_preview_basis_drift_supersession()
        }
        BridgeAsyncCompletionSupersessionClass::PreviewDiscarded => {
            BridgeAsyncCompletionCounters::classified_preview_discarded_supersession()
        }
        BridgeAsyncCompletionSupersessionClass::SignalGenerationSuperseded => {
            BridgeAsyncCompletionCounters::classified_signal_generation_supersession()
        }
    }
}
