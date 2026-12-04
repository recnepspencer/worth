//! Prepare the aftermath records contributed to the original commit.
//!
//! An operation that declares no external effect derives nothing and pushes
//! nothing: the absence of a record is what makes ordinary commits pay zero
//! (R8.4).

use worth_query_execution_kernel::facade::{
    CommitRecordContributor, CommitRecordPreparationDenied, CommitRecords,
};
use worth_query_execution_layout::facade::schema_layout::WorthQueryPrimaryGraphLayout;
use worth_query_installation::facade::InstalledExternalEffectContract;
use worth_relational::facade::history::BranchId;

use super::{
    bind_dispatch_outbox_create_intent, derive_external_effect_correlation_identity,
    ExternalEffectCorrelationBasis, WorthQueryAftermathDerivationFailure,
    WorthQueryDispatchOutboxRecord, WorthQueryPendingAftermathCausality,
    WorthQueryPendingDispatchOutbox,
};
use crate::domain_computation::primary_graph::application_attempt::{
    WorthQueryApplicationAttemptAffinity, WorthQueryApplicationCommitOutcomeIdentity,
    WorthQueryApplicationIdempotencyBinding,
};

pub(crate) struct AftermathCommitRecords<'a> {
    causality: Option<&'a WorthQueryPendingAftermathCausality>,
    dispatch: DispatchOutboxBasis<'a>,
    layout: &'a WorthQueryPrimaryGraphLayout,
    pending_dispatch: Option<WorthQueryPendingDispatchOutbox>,
}

impl<'a> AftermathCommitRecords<'a> {
    pub(crate) fn new(
        layout: &'a WorthQueryPrimaryGraphLayout,
        causality: Option<&'a WorthQueryPendingAftermathCausality>,
        affinity: &'a WorthQueryApplicationAttemptAffinity,
        external_effect: &'a InstalledExternalEffectContract,
        external_payload: Option<&'a [u8]>,
        idempotency: WorthQueryApplicationIdempotencyBinding,
        outcome_identity: WorthQueryApplicationCommitOutcomeIdentity,
    ) -> Self {
        Self {
            causality,
            dispatch: DispatchOutboxBasis {
                external_effect,
                external_payload,
                operation_slot: affinity.operation(),
                operation_version: affinity.installed_binding().generation(),
                idempotency,
                outcome_identity,
                branch: affinity.branch(),
            },
            layout,
            pending_dispatch: None,
        }
    }

    pub(crate) fn into_pending_dispatch(self) -> Option<WorthQueryPendingDispatchOutbox> {
        self.pending_dispatch
    }
}

impl CommitRecordContributor for AftermathCommitRecords<'_> {
    fn stage_records(
        &mut self,
        mut records: CommitRecords<'_>,
    ) -> Result<(), CommitRecordPreparationDenied> {
        let record = derive_dispatch_outbox_record(&self.dispatch)
            .map_err(|_| CommitRecordPreparationDenied)?;
        let partition = records.partition();
        if let Some(causality) = self.causality {
            records.append(super::causal_fact::create_intent(
                self.layout.provider_aftermath_causality(),
                causality,
                self.dispatch.outcome_identity,
                partition,
            ));
        }
        if let Some((intent, pending)) = bind_dispatch_outbox_create_intent(
            Some(self.layout.provider_dispatch_outbox()),
            record.as_ref(),
            partition,
        ) {
            records.append(intent);
            self.pending_dispatch = Some(pending);
        }
        Ok(())
    }
}

/// The operation-side facts that bind one dispatch correlation.
pub(crate) struct DispatchOutboxBasis<'a> {
    pub external_effect: &'a InstalledExternalEffectContract,
    pub external_payload: Option<&'a [u8]>,
    pub operation_slot: &'a str,
    pub operation_version: u64,
    pub idempotency: WorthQueryApplicationIdempotencyBinding,
    pub outcome_identity: WorthQueryApplicationCommitOutcomeIdentity,
    pub branch: &'a BranchId,
}

/// Derives the durable outbox record for a declared external effect.
///
/// Returns `None` for `InstalledExternalEffectContract::None` without touching
/// canonicalization, so an undeclared operation performs no derivation work.
pub(crate) fn derive_dispatch_outbox_record(
    basis: &DispatchOutboxBasis<'_>,
) -> Result<Option<WorthQueryDispatchOutboxRecord>, WorthQueryAftermathDerivationFailure> {
    let InstalledExternalEffectContract::Declared {
        correlation_family, ..
    } = basis.external_effect
    else {
        return Ok(None);
    };
    let payload = basis
        .external_payload
        .ok_or(WorthQueryAftermathDerivationFailure::MissingExternalPayload)?;
    let correlation =
        derive_external_effect_correlation_identity(ExternalEffectCorrelationBasis {
            correlation_family: correlation_family.clone(),
            operation_slot: basis.operation_slot,
            operation_version: basis.operation_version,
            outcome_identity: basis.outcome_identity.get(),
            idempotency_key: basis.idempotency.key_identity(),
            branch: &basis.branch.0,
        })?;
    Ok(WorthQueryDispatchOutboxRecord::from_installed_contract(
        correlation,
        basis.external_effect,
        payload.to_vec(),
        basis.outcome_identity.get(),
    )
    .map(|record| record.with_operation_slot(basis.operation_slot)))
}
