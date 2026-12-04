//! First-use reversal derives its canonical lineage at the exact selected basis.
use super::*;
use worth_query_declaration::archive_decode_authority::ARCHIVE_DECODE;
use worth_query_execution_query::facade::ports::ApplicationRuntimeCoreInternalPort as _;
use worth_query_execution_runtime::facade::ports::AdvancementPhaseInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
use {
    crate::domain_computation::application_aftermath::{
        WorthQueryCorrectionLineageBinding, WorthQueryRecordedCorrectionSource,
    },
    worth_query_execution_lineage::facade::aftermath_causal_role::WorthQueryAftermathCausalRole,
};

pub(super) fn source_locator<Schema>(
    source: &WorthQuerySelectedCorrectionSource<'_, Schema>,
) -> WorthQueryRecordedCorrectionSource {
    WorthQueryRecordedCorrectionSource::from_untrusted_parts(
        ARCHIVE_DECODE,
        source.ancestry().source().identity().clone(),
        source.occurrence().commit_reference().clone(),
        source.occurrence().member(),
    )
}

pub(super) fn reverse_lineage<Schema: ApplicationSchema>(
    target: &WorthQuerySelectedProductOperation<'_, Schema>,
    phase: &WorthQueryAdvancementPhase<'_>,
    source: &WorthQuerySelectedCorrectionSource<'_, Schema>,
) -> Result<WorthQueryCorrectionLineageBinding, WorthQueryCorrectionDerivationDenial> {
    use WorthQueryCorrectionDerivationDenial as Denial;
    let locator = source_locator(source);
    let execution = phase
        .execution_request_for(target.application().inner.runtime.product_runtime_ref())
        .map_err(|_| Denial::ForeignPhase)?;
    if target
        .application()
        .inner
        .runtime
        .primary_provider_ref()
        .reversal_of_source_at_basis(&execution, target.product().relational_basis(), &locator)
        .map_err(Denial::History)?
        .is_some()
    {
        return Err(Denial::SourceAlreadyReversed);
    }
    reverse_identity(source)
}

pub(super) fn reverse_identity<Schema>(
    source: &WorthQuerySelectedCorrectionSource<'_, Schema>,
) -> Result<WorthQueryCorrectionLineageBinding, WorthQueryCorrectionDerivationDenial> {
    use WorthQueryCorrectionDerivationDenial as Denial;
    let locator = source_locator(source);
    match source.occurrence().causality() {
        None => Ok(WorthQueryCorrectionLineageBinding::reverse(locator, None)),
        Some(fact) => match fact.role() {
            WorthQueryAftermathCausalRole::RecordedReapply => {
                Ok(WorthQueryCorrectionLineageBinding::reverse(
                    fact.correction_lineage().root().clone(),
                    Some(locator),
                ))
            }
            WorthQueryAftermathCausalRole::RecordedReverse => Err(Denial::UnsupportedSourceMeaning),
        },
    }
}
