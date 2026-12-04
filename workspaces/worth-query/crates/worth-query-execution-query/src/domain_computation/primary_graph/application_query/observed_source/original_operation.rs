//! Source DATA records the exact old basis; fresh query admission recreates proof.
use super::*;

use crate::domain_computation::primary_graph::ReadObservationRuntimeExt;

use crate::domain_computation::primary_graph::WorthQueryOriginalOperationDenial as D;

use worth_query_execution_lineage::facade::ports::ObservedSourceInternalPort as _;

use worth_query_execution_runtime::facade::ports::ProductBranchInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductObservationLeaseInternalPort as _;
use worth_relational::facade::identity::EntityId;
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct WorthQueryOriginalSourceData {
    owner: worth_foundational::facade::DurableWorldOwnerIdentity,
    commit: u64,
    branch: String,
    query: [u8; 32],
    root: EntityId,
    parameters: Vec<u8>,
    scope: Vec<u8>,
    commitment: [u8; 32],
    result_set: bool,
}
pub enum WorthQueryReadmittedOriginalSource<Q> {
    Row(WorthQueryObservedSource<Q>),
    ResultSet(WorthQueryObservedResultSet<Q>),
}
pub fn capture_original_operation_source<Q>(
    source: &WorthQueryObservedSource<Q>,
    result_set: bool,
    _: &worth_query_execution_contracts::facade::WorthQueryProgramPublicationAccess,
) -> Result<WorthQueryOriginalSourceData, D> {
    let commit = source
        .selected_product_commit()
        .ok_or(D::OwnershipMaterialUnavailable)?;
    let locator = source.scope_selector().locator();
    let fields = locator
        .field_path()
        .fields()
        .iter()
        .map(|field| field.as_str())
        .collect::<Vec<_>>();
    Ok(WorthQueryOriginalSourceData {
        owner: commit
            .owner_identity()
            .durable()
            .ok_or(D::OwnershipMaterialUnavailable)?,
        commit: commit.ordinal(),
        branch: source.branch().0.as_str().to_owned(),
        query: *source.query_identity().as_bytes(),
        root: source.model_root(),
        parameters: rmp_serde::to_vec(source.parameters().bindings())
            .map_err(|_| D::OwnershipMaterialUnavailable)?,
        scope: rmp_serde::to_vec(&(
            locator.aspect().aspect_key().as_str(),
            fields,
            source.scope_selector().value(),
            source.scope_selector().subject(),
        ))
        .map_err(|_| D::OwnershipMaterialUnavailable)?,
        commitment: source.idempotency_identity().bytes(),
        result_set,
    })
}

fn unavailable<T>(_: T) -> D {
    D::OwnershipMaterialUnavailable
}

mod coordination;
