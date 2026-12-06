//! Exact read custody for one original publication on a workspace mainline.
use super::*;
use crate::branch::ProductBranchAncestorSelectionDenial as Denial;
use crate::history::{AncestorSelectionPath, CompositeAncestorSelectionDenial};
use crate::identity::readmission::{
    readmit_incarnation, readmit_memory_incarnation, readmit_recorded_commit,
};
use worth_execution::ExecutionRequest;
use worth_foundational::facade::RecordedProductBranchReference;

pub(in super::super) fn observe_original_publication_ancestor<D, I, E, Ctx, T>(
    owner: &RuntimeWorldOwnerRoot<D, I, E, Ctx, T>,
    execution: &ExecutionRequest<'_, '_>,
    receiver: &ProductBranchObservation,
    original: &RecordedProductBranchReference,
    maximum: Option<NonZeroUsize>,
) -> Result<ProductBranchObservation, Denial>
where
    D: Copy + Ord + std::fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    require_available_occurrence(owner, receiver.lifecycle_incarnation())
        .map_err(Denial::Branch)?;
    let _operation = owner
        .reserve_creation_operation()
        .map_err(|()| Denial::Branch(RuntimeWorldBranchAdmissionDenial::OwnerUnavailable))?;
    let branches = &owner.state.branches;
    branches
        .branch_cell_by_lifecycle(receiver.lifecycle_incarnation())
        .filter(|cell| !cell.is_retired_or_retiring())
        .ok_or(Denial::Branch(
            RuntimeWorldBranchAdmissionDenial::RetiredBranch,
        ))?;
    let refused = || Denial::History(CompositeAncestorSelectionDenial::NotAncestor);
    let world = owner.owner_identity();
    let (source, name, generation) = match original {
        RecordedProductBranchReference::Home(reference) => (
            readmit_incarnation(world, reference.incarnation()),
            reference.branch().name(),
            reference.generation().get(),
        ),
        RecordedProductBranchReference::Memory(reference) => (
            readmit_memory_incarnation(world, reference),
            reference.branch(),
            reference.generation(),
        ),
    };
    let source = source.ok_or_else(refused)?;
    let stays_on_receiver = source == receiver.lifecycle_incarnation()
        && name == receiver.branch_identity().name().as_str()
        && generation <= receiver.reference_generation().get();
    if !stays_on_receiver
        && !branches.continues_workspace_publication(
            receiver.lifecycle_incarnation(),
            source,
            generation,
        )
    {
        return Err(refused());
    }
    let source_commit =
        readmit_recorded_commit(world, original.selected_commit()).ok_or_else(refused)?;
    let ancestor = owner
        .state
        .history
        .select_ancestor(
            AncestorSelectionPath::Retained,
            execution,
            receiver.selected_commit(),
            &source_commit,
            maximum,
        )
        .map_err(Denial::History)?;
    observe_retained(
        owner,
        (receiver.branch_identity(), receiver.lifecycle_incarnation()),
        ProductBranchReferenceGeneration::readmitted(generation),
        ancestor.shared_source(),
    )
    .map_err(Denial::Branch)
}
