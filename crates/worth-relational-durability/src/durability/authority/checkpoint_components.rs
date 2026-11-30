//! Exact current cells and external obligations, retained by the actual capture.
use worth_relational_branch::internal_port::branch::basis::AdmittedRelationalBranchBasisFieldsPort as _;
use worth_relational_branch::internal_port::branch::basis_descriptor_owner::RelationalBranchBasisDescriptorOwnerPort as _;
pub mod complete;
use crate::durability::data::DurableBranchRootSchemaImage;
use crate::durability::data::RelationalCheckpointEmptyComponent;
pub(in crate::internal_port::durability) use complete::capture_complete;
pub use complete::CapturedCompleteComponents;
pub(in crate::internal_port::durability) use complete::CompleteComponentHolds;
use std::collections::BTreeMap;
use std::sync::Arc;
use worth_relational_branch::internal_port::branch::basis_descriptor::RelationalBranchBasisDescriptor;
use worth_relational_branch::internal_port::branch::root::RelationalBranchRoot;
use worth_relational_branch::internal_port::branch::root_checkpoint::RelationalBranchRootCheckpoint;
use worth_relational_branch::internal_port::runtime::state::subsystems::history::HistorySubsystem;
use worth_relational_contracts::internal_port::durability::data::recovery_errors::{
    DurabilityError, RecoveryFailureClass,
};
use worth_relational_contracts::internal_port::history::data::coordinates::CommitId;

pub struct CapturedComponents {
    pub roots: Vec<RelationalBranchRootCheckpoint>,
    pub canonical: BTreeMap<CommitId, Vec<RelationalBranchBasisDescriptor>>,
    pub empty: Vec<RelationalCheckpointEmptyComponent>,
    pub empty_schemas: Vec<DurableBranchRootSchemaImage>,
    // The same actual observations outlive the original external lease release.
    pub held:
        Vec<worth_relational_branch::internal_port::branch::basis::AdmittedRelationalBranchBasis>,
}

pub fn capture(history: &HistorySubsystem) -> Result<CapturedComponents, DurabilityError> {
    let mut held = history.external_checkpoint_components();
    let mut observations = BTreeMap::new();
    for branch in history.branch_ids_snapshot() {
        let cell = history
            .branch_cell(&branch)
            .ok_or_else(|| corrupt("current branch disappeared"))?;
        let root = cell
            .root()
            .ok_or_else(|| corrupt("current branch has no root"))?;
        let descriptor =
            worth_relational_branch::internal_port::branch::basis_admission::descriptor_for_cell(
                &cell, &root,
            )
            .map_err(|cause| corrupt(format!("component observation: {cause:?}")))?;
        // Capture also runs through the actual pre-service/closing owner. It
        // retains this already-selected cell, without reopening user admission.
        let binding = cell
            .head_retention()
            .binding()
            .map_err(|cause| corrupt(format!("component retention binding: {cause:?}")))?;
        let basis =
            worth_relational_branch::internal_port::branch::basis_admission::issue_admitted_relational_branch_basis_with_retention(
                descriptor.clone(),
                cell.identity().clone(),
                root.clone(),
                Some(cell.publication_cell()),
                &binding,
            )
            .map_err(|cause| corrupt(format!("component capture custody: {cause:?}")))?;
        let basis = cell
            .register_basis(basis)
            .map_err(|cause| corrupt(format!("component capture registration: {cause:?}")))?;
        held.push(basis);
        insert(&mut observations, descriptor, root)?;
    }
    for basis in &held {
        insert(
            &mut observations,
            basis.descriptor().clone(),
            basis.owner_inner().root.clone(),
        )?;
    }
    let mut roots = BTreeMap::new();
    let mut canonical = BTreeMap::<CommitId, Vec<_>>::new();
    let mut empty = Vec::new();
    let mut schemas = BTreeMap::new();
    for (_, (descriptor, root)) in observations {
        match descriptor.reference().target() {
            worth_foundational::FoundationalBranchTarget::Empty => {
                if root.id() != 0 || root.descriptor().is_some() {
                    return Err(corrupt("Empty component has canonical root"));
                }
                let image = DurableBranchRootSchemaImage::capture(root.schema_authority())
                    .map_err(|cause| corrupt(cause.to_string()))?;
                let digest = image.carrier_digest();
                schemas.entry(digest).or_insert(image);
                empty.push(RelationalCheckpointEmptyComponent {
                    descriptor,
                    schema_carrier_digest: digest,
                });
            }
            worth_foundational::FoundationalBranchTarget::Basis(target) => {
                let commit = CommitId(target.selected_commit_id());
                if root.commit_id() != Some(commit) || root.descriptor() != Some(target.roots()) {
                    return Err(corrupt("component root disagrees with actual observation"));
                }
                if let Some(prior) = roots.insert(commit, root.clone())
                    && !Arc::ptr_eq(&prior, &root)
                {
                    return Err(corrupt("competing component roots"));
                }
                canonical.entry(commit).or_default().push(descriptor);
            }
        }
    }
    Ok(CapturedComponents {
        roots: roots
            .into_iter()
            .map(|(id, root)| RelationalBranchRootCheckpoint::new(id, root))
            .collect(),
        canonical,
        empty,
        empty_schemas: schemas.into_values().collect(),
        held,
    })
}

fn insert(
    observations: &mut BTreeMap<
        Vec<u8>,
        (RelationalBranchBasisDescriptor, Arc<RelationalBranchRoot>),
    >,
    descriptor: RelationalBranchBasisDescriptor,
    root: Arc<RelationalBranchRoot>,
) -> Result<(), DurabilityError> {
    let descriptor = descriptor
        .in_canonical_frame()
        .map_err(|cause| corrupt(format!("component frame: {cause:?}")))?;
    let key = rmp_serde::to_vec_named(&descriptor).map_err(|cause| corrupt(cause.to_string()))?;
    if let Some((_, prior)) = observations.insert(key, (descriptor, root.clone()))
        && !Arc::ptr_eq(&prior, &root)
    {
        return Err(corrupt("one component selects competing roots"));
    }
    Ok(())
}
fn corrupt(detail: impl Into<String>) -> DurabilityError {
    DurabilityError::new(RecoveryFailureClass::CorruptCheckpoint, detail)
}
