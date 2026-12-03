//! Exact axes on which two product branch reference snapshots differ.
use super::super::reference_snapshot::ProductBranchReferenceSnapshot;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProductBranchObservationMismatchAxis {
    OwnerIdentity,
    BranchIdentity,
    LifecycleIncarnation,
    ReferenceGeneration,
    SelectedCompositeCommit,
    CompositeBasis,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProductBranchObservationMismatch {
    axes: Vec<ProductBranchObservationMismatchAxis>,
}

impl ProductBranchObservationMismatch {
    pub fn axes(&self) -> &[ProductBranchObservationMismatchAxis] {
        &self.axes
    }

    pub(super) fn between(
        expected: &ProductBranchReferenceSnapshot,
        observed: &ProductBranchReferenceSnapshot,
    ) -> Option<Self> {
        let mut axes = Vec::new();
        if expected.owner() != observed.owner() {
            axes.push(ProductBranchObservationMismatchAxis::OwnerIdentity);
        }
        if expected.branch() != observed.branch() {
            axes.push(ProductBranchObservationMismatchAxis::BranchIdentity);
        }
        if expected.lifecycle() != observed.lifecycle() {
            axes.push(ProductBranchObservationMismatchAxis::LifecycleIncarnation);
        }
        if expected.generation() != observed.generation() {
            axes.push(ProductBranchObservationMismatchAxis::ReferenceGeneration);
        }
        if expected.commit().identity() != observed.commit().identity() {
            axes.push(ProductBranchObservationMismatchAxis::SelectedCompositeCommit);
        }
        if crate::basis::compare_exact(expected.commit().basis(), observed.commit().basis())
            .is_err()
        {
            axes.push(ProductBranchObservationMismatchAxis::CompositeBasis);
        }
        (!axes.is_empty()).then_some(Self { axes })
    }
}
