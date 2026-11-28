use std::sync::Arc;
use worth_signal::facade::ResourceRevalidationReport;

use super::class::BridgeAsyncForwardCausalityClass;
use super::counters::BridgeAsyncForwardCausalityCounters;
use super::lineage::BridgeAsyncRevalidationLineage;
use super::rejection::{
    rejected, BridgeAsyncForwardCausalityRejection, BridgeAsyncForwardCausalityRejectionKind,
};
use crate::source::AdmittedBridgeAsyncRequestIdentity;

pub(super) fn finalize_revalidation_lineage(
    prior: AdmittedBridgeAsyncRequestIdentity,
    newer: AdmittedBridgeAsyncRequestIdentity,
    resource_report: &ResourceRevalidationReport,
) -> Result<BridgeAsyncRevalidationLineage, BridgeAsyncForwardCausalityRejection> {
    let newer = newer
        .inherit_runtime(&prior)
        .ok_or_else(super::runtime_binding::runtime_mismatch)?;
    let admitted = resource_report.admitted_revalidation().ok_or_else(|| {
        rejected(
            BridgeAsyncForwardCausalityRejectionKind::RevalidationAdmissionMissing,
            "revalidation report must admit one replacement request",
        )
    })?;
    let class = classify_revalidation_class(&prior, &newer, resource_report)?;
    let counters = match class {
        BridgeAsyncForwardCausalityClass::RevalidationAfterTruthBasisDrift => {
            BridgeAsyncForwardCausalityCounters::one_revalidation_after_truth_basis_drift()
        }
        BridgeAsyncForwardCausalityClass::RevalidationAfterPreviewBasisDrift => {
            BridgeAsyncForwardCausalityCounters::one_revalidation_after_preview_basis_drift()
        }
        _ => unreachable!(),
    };
    Ok(BridgeAsyncRevalidationLineage::new(
        prior.clone(),
        newer.clone(),
        class,
        counters,
        Arc::from(format!(
            "bridge-async-forward-causality|class={class:?}|prior={}|newer={}|prior-basis={}|newer-basis={}|freshness-class={:?}|freshness-digest={}|expected-active={}|forced-active={}|decision={}",
            prior.request_identity().as_str(),
            newer.request_identity().as_str(),
            prior.basis_binding().truth_view_basis().digest(),
            newer.basis_binding().truth_view_basis().digest(),
            admitted.freshness_decision().class(),
            admitted.freshness_decision().freshness_digest(),
            admitted.expected_active().map(|handle| format!("{}#{}", handle.request_id().get(), handle.generation().get())).unwrap_or_else(|| "-".to_owned()),
            admitted.forced_active_handle().map(|handle| format!("{}#{}", handle.request_id().get(), handle.generation().get())).unwrap_or_else(|| "-".to_owned()),
            admitted.decision_digest().as_str(),
        )),
    ))
}

fn classify_revalidation_class(
    prior: &AdmittedBridgeAsyncRequestIdentity,
    newer: &AdmittedBridgeAsyncRequestIdentity,
    report: &ResourceRevalidationReport,
) -> Result<BridgeAsyncForwardCausalityClass, BridgeAsyncForwardCausalityRejection> {
    let admitted = report.admitted_revalidation().ok_or_else(|| {
        rejected(
            BridgeAsyncForwardCausalityRejectionKind::RevalidationAdmissionMissing,
            "revalidation report must admit one replacement request",
        )
    })?;
    if admitted.forced_active_handle().is_some() {
        return Err(rejected(
            BridgeAsyncForwardCausalityRejectionKind::StaleSignalGenerationRejected,
            "revalidation lineage cannot admit from forced-active signal generation drift",
        ));
    }
    if admitted.admitted_request().handle() != newer.request_handle() {
        return Err(rejected(
            BridgeAsyncForwardCausalityRejectionKind::PriorAndNewerSignalHandleMismatch,
            "revalidation report must align to the newer bridge async request handle",
        ));
    }
    if prior.lowered().declaration_identity() != newer.lowered().declaration_identity() {
        return Err(rejected(
            BridgeAsyncForwardCausalityRejectionKind::PriorAndNewerDeclarationMismatch,
            "revalidation lineage must stay within one bridge async declaration identity",
        ));
    }
    if prior.basis_binding().truth_view_basis().digest()
        != newer.basis_binding().truth_view_basis().digest()
    {
        let prior_basis = prior.basis_binding().truth_view_basis();
        let newer_basis = newer.basis_binding().truth_view_basis();
        if prior_basis.preview_session().is_some() && newer_basis.preview_session().is_some() {
            return Ok(BridgeAsyncForwardCausalityClass::RevalidationAfterPreviewBasisDrift);
        }
        return Ok(BridgeAsyncForwardCausalityClass::RevalidationAfterTruthBasisDrift);
    }
    Err(rejected(
        BridgeAsyncForwardCausalityRejectionKind::BasisDriftRequiredForRevalidation,
        "revalidation lineage requires truth-view basis drift",
    ))
}
