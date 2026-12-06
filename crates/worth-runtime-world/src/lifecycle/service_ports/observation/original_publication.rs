use super::*;
use crate::identity::ProductBranchIncarnation;

impl RuntimeWorldObservationPort {
    /// Whether the source publication's reference was replaced by a recorded
    /// chain of workspace adoptions ending at the current serving reference.
    /// The source generation must be covered by the head that was replaced.
    pub fn continues_workspace_publication(
        &self,
        receiver: ProductBranchIncarnation,
        source: ProductBranchIncarnation,
        source_generation: u64,
    ) -> Result<bool, RuntimeWorldOwnerUnavailable> {
        Ok(self
            .service()?
            .continues_workspace_publication(receiver, source, source_generation))
    }

    /// Pin the exact retained first-parent commit of an original publication.
    /// Cross-branch selection requires recorded workspace adoption continuity.
    pub fn observe_original_publication_ancestor(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        receiver: &crate::branch::ProductBranchObservation,
        original: &worth_foundational::facade::RecordedProductBranchReference,
        maximum: Option<std::num::NonZeroUsize>,
    ) -> Result<
        crate::branch::ProductBranchObservation,
        ServiceDenial<crate::branch::ProductBranchAncestorSelectionDenial>,
    > {
        self.service()?
            .observe_original_publication_ancestor(execution, receiver, original, maximum)
            .map_err(ServiceDenial::Denied)
    }

    /// Observe actual resident owner artifacts explicitly, without claiming
    /// Home durability or acquiring any performed/live result authority.
    pub fn observe_memory_original_publication(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        effect: worth_relational::facade::durability::ObservedRelationalMemoryCommit,
    ) -> Result<
        crate::history::WorldObservedMemoryPublication,
        ServiceDenial<crate::history::WorldReadmittedPublicationDenial>,
    > {
        self.service()?
            .observe_memory_original_publication(execution, effect)
            .map_err(ServiceDenial::Denied)
    }
    /// Observe one durable Home's original World occurrence and Native effect
    /// without pinning live history, so retired commits remain replayable.
    pub fn observe_home_original_publication(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        effect: worth_relational::facade::durability::ReadmittedRelationalAssociatedEffect,
    ) -> Result<
        crate::history::WorldObservedHomePublication,
        ServiceDenial<crate::history::WorldReadmittedPublicationDenial>,
    > {
        self.service()?
            .observe_home_original_publication(execution, effect)
            .map_err(ServiceDenial::Denied)
    }
    /// Observe one durable Home's original World occurrence and Native effect,
    /// also resolving the recorded empty-branch before component when needed
    /// for first-generation component export.
    pub fn observe_home_original_publication_with_before_component(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        effect: worth_relational::facade::durability::ReadmittedRelationalAssociatedEffect,
    ) -> Result<
        crate::history::WorldObservedHomePublication,
        ServiceDenial<crate::history::WorldReadmittedPublicationDenial>,
    > {
        self.service()?
            .observe_home_original_publication_with_before_component(execution, effect)
            .map_err(ServiceDenial::Denied)
    }
    /// Read the original durable occurrence for this exact Native owner-admitted
    /// effect. Reconstruction reads the selected World image and bounded tails;
    /// it never executes a handler, publishes, or manufactures a live result.
    pub fn readmitted_native_publication(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        effect: worth_relational::facade::durability::ReadmittedRelationalAssociatedEffect,
    ) -> Result<
        crate::history::WorldReadmittedPublication,
        ServiceDenial<crate::history::WorldReadmittedPublicationDenial>,
    > {
        self.service()?
            .readmitted_native_publication(execution, effect)
            .map_err(ServiceDenial::Denied)
    }
}
