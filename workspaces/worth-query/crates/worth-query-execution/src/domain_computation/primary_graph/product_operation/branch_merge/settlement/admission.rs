//! The installed publication owner admits settlement judgment at trusted time.
use super::staging::SettlementJudgment;
use super::{Denial, WorthQueryPrimaryGraphApplicationRuntime};
use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;
use worth_query_execution_lineage::facade::ports::PrimaryGraphIntegrationHandleInternalPort as _;
use worth_query_execution_query::facade::ports::ApplicationRuntimeCoreInternalPort as _;
use worth_query_installation::facade::ApplicationSchema;
use worth_relational::facade::branch::AdmittedRelationalBranchBasis;

/// Issue scoped Native admission after the branch operation has selected the
/// exact target and a trusted instant. Preview judgment uses the same target
/// rules and hands no transaction or publication custody to the caller.
pub(in super::super) fn judgment<'a, Schema: ApplicationSchema>(
    application: &'a WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    target: &AdmittedRelationalBranchBasis,
) -> Result<SettlementJudgment<'a>, Denial> {
    let admitted_at = application
        .inner
        .settlement_admitted_at(target.identity().branch_id())
        .map_err(Denial::TrustedTime)?;
    let publication = application
        .inner
        .runtime
        .primary_provider_ref()
        .graph_ref()
        .application_publication_ref()
        .ok_or(Denial::NotAdmissible)?;
    Ok(SettlementJudgment {
        installed: &publication.native,
        proof: publication
            .owner
            .admit_branch_settlement(worth_proof::BranchSettlementTarget {
                runtime_instance: target.identity().runtime_instance_id(),
                root: target.descriptor().root_identity(),
                truth_version: target.truth_version().as_u64(),
            }),
        admitted_at,
    })
}
