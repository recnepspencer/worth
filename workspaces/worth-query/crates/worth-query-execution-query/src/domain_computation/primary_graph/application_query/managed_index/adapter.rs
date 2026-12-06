//! Installed typed callbacks; root erasure stays private to their actual adapter.
use super::invocation::{decoded_provider, provider_result};
use super::*;
use crate::domain_computation::primary_graph::access_strategy::coverage::{
    CandidateSelection, CoverageFrame, CoverageVerifier,
};
use crate::domain_computation::provider_session::WorthQueryGraphWorkSessionIdentity as Session;
use std::{any::Any, sync::Arc};
use worth_execution::{ExecutionRequest, WorkLedgerEvent};
use worth_query_declaration::facade::{
    application_query::ApplicationManagedIndexBinding, application_schema::ApplicationSchema,
};
use worth_query_installation::facade::WorthQueryInstalledManagedIndex;

mod candidate_selection;
mod checkpoint;
mod execution;
mod fold;
mod history;
pub(super) use execution::ErasedIndexExecutor;

pub trait InstalledIndexProvider<S, I>: Send + Sync
where
    S: ApplicationSchema,
    I: ApplicationManagedIndexBinding<S>,
{
    fn is_checkpointed(&self) -> bool;
    fn readmit_checkpoint(
        &self,
        artifact: &worth_relational::facade::runtime::ManagedIndexCheckpointArtifact,
    ) -> Option<Box<dyn Any + Send + Sync>>;
    fn checkpoint_root(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        nodes: &(dyn Any + Send + Sync),
        position: &worth_relational::facade::runtime::ManagedIndexCheckpointPosition,
    ) -> Result<Option<Vec<u8>>, String>;
    fn inspect_pages(
        &self,
        nodes: &(dyn Any + Send + Sync),
        inspection: &mut nodes::pages::inspection::PageInspection,
    ) -> Result<(), WorthQueryManagedIndexStop>;
    fn installed(&self) -> &WorthQueryInstalledManagedIndex<S, I>;
    fn coverage_authority(&self) -> &worth_proof::ManagedIndexCoverageAuthority;
    fn requires_verified_footprint(&self) -> bool;
    fn realized_authority(&self) -> worth_proof::RealizedFootprintAuthority;
    fn verify_realized(
        &self,
        captured: &super::realized_footprint::CheckedManagedFootprintCapture<'_>,
    ) -> Result<worth_proof::VerifiedRealizedFootprint, WorthQueryManagedIndexStop>;
    fn build(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        build_session: Session,
        image: source_rows::SourceImageView<'_>,
        checkpoint: Option<Box<dyn Any + Send + Sync>>,
    ) -> Result<Arc<dyn Any + Send + Sync>, WorthQueryManagedIndexWorkDenial>;
    fn candidates<'frame, 'loan>(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        frame: CoverageFrame<'frame, 'loan>,
    ) -> Result<CandidateSelection<'frame, 'loan>, WorthQueryManagedIndexWorkDenial>;
    fn fold(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        image: source_rows::SourceImageView<'_>,
        nodes: &(dyn Any + Send + Sync),
        rows: &index_fold::IndexRows<'_, S, I>,
        output: &mut dyn Any,
    ) -> Result<(), WorthQueryManagedIndexWorkDenial>;
    fn historical_candidate_relevant(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        before: source_rows::SourceImageView<'_>,
        after: source_rows::SourceImageView<'_>,
        probe: &worth_foundational::facade::AspectValue,
        material: &worth_relational::facade::history::RelationalAuthoredManagedSourceMaterial,
    ) -> Result<bool, WorthQueryManagedIndexWorkDenial>;
    fn update(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        before: source_rows::SourceImageView<'_>,
        after: source_rows::SourceImageView<'_>,
        changes: &[WorthQueryManagedIndexSourceChange],
        nodes: &(dyn Any + Send + Sync),
    ) -> Result<Arc<dyn Any + Send + Sync>, WorthQueryManagedIndexWorkDenial>;
}

pub struct TypedIndexProvider<
    S: ApplicationSchema,
    I: ApplicationManagedIndexBinding<S>,
    P: WorthQueryManagedIndexProvider<S, I>,
> {
    pub installed: WorthQueryInstalledManagedIndex<S, I>,
    pub provider: Arc<P>,
    pub predicate: Option<Arc<dyn super::predicate::PredicateFactory>>,
    pub refinement: Option<refinement::RefinementCallbacks<S, I, P>>,
    pub coverage: CoverageVerifier,
    pub require_verified_footprint: bool,
    pub bindings:
        worth_query_installation::facade::WorthQueryInstalledApplicationValueBindingCatalog,
}

impl<S, I, P> InstalledIndexProvider<S, I> for TypedIndexProvider<S, I, P>
where
    S: ApplicationSchema + 'static,
    I: ApplicationManagedIndexBinding<S>,
    P: WorthQueryManagedIndexProvider<S, I>,
{
    fn is_checkpointed(&self) -> bool {
        P::CHECKPOINTED
    }

    fn readmit_checkpoint(
        &self,
        artifact: &worth_relational::facade::runtime::ManagedIndexCheckpointArtifact,
    ) -> Option<Box<dyn Any + Send + Sync>> {
        self.provider
            .readmit_root(artifact)
            .map(|node| Box::new(node) as Box<dyn Any + Send + Sync>)
    }

    fn checkpoint_root(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        nodes: &(dyn Any + Send + Sync),
        position: &worth_relational::facade::runtime::ManagedIndexCheckpointPosition,
    ) -> Result<Option<Vec<u8>>, String> {
        self.encode_checkpoint_root(execution, nodes, position)
    }
    fn inspect_pages(
        &self,
        nodes: &(dyn Any + Send + Sync),
        inspection: &mut nodes::pages::inspection::PageInspection,
    ) -> Result<(), WorthQueryManagedIndexStop> {
        let backing = nodes
            .downcast_ref::<node_backing::ProviderNodeBacking<S, I, P>>()
            .ok_or(WorthQueryManagedIndexStop::ForeignNode)?;
        backing.nodes.inspect_pages(inspection);
        Ok(())
    }
    fn installed(&self) -> &WorthQueryInstalledManagedIndex<S, I> {
        &self.installed
    }
    fn coverage_authority(&self) -> &worth_proof::ManagedIndexCoverageAuthority {
        self.coverage.authority()
    }
    fn requires_verified_footprint(&self) -> bool {
        self.require_verified_footprint
    }

    fn realized_authority(&self) -> worth_proof::RealizedFootprintAuthority {
        self.coverage.realized_authority()
    }
    fn verify_realized(
        &self,
        captured: &super::realized_footprint::CheckedManagedFootprintCapture<'_>,
    ) -> Result<worth_proof::VerifiedRealizedFootprint, WorthQueryManagedIndexStop> {
        self.coverage.verify_realized(captured)
    }
    fn build(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        build_session: Session,
        image: source_rows::SourceImageView<'_>,
        checkpoint: Option<Box<dyn Any + Send + Sync>>,
    ) -> Result<Arc<dyn Any + Send + Sync>, WorthQueryManagedIndexWorkDenial> {
        let checkpoint = checkpoint::typed_node::<P::Node>(checkpoint)?;
        let (nodes, structure) = build::build::<S, I, P>(
            execution,
            self.provider.as_ref(),
            build_session,
            image,
            checkpoint,
        )?;
        node_backing::retain::<S, I, P>(execution, nodes, structure).map_err(Into::into)
    }
    fn candidates<'frame, 'loan>(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        frame: CoverageFrame<'frame, 'loan>,
    ) -> Result<CandidateSelection<'frame, 'loan>, WorthQueryManagedIndexWorkDenial> {
        let image = frame.image;
        let probe = frame.probe;
        let payload = frame.nodes;
        decoded_provider(execution, image.bindings, |control, session| {
            let source_control = image
                .source_budget
                .map(|budget| control.under_source(budget));
            let control = source_control.as_ref().unwrap_or(control);
            let probe = session
                .decode_managed_probe::<I::ProbeBinding>(probe)
                .ok_or_else(|| {
                    control.refuse(WorthQueryManagedIndexStop::ValueDecode(
                        session
                            .denial()
                            .expect("failed managed probe latches its refusal"),
                    ))
                })?;
            let nodes = payload
                .as_ref()
                .downcast_ref::<node_backing::ProviderNodeBacking<S, I, P>>()
                .ok_or_else(|| {
                    WorthQueryManagedIndexWorkDenial::Controlled(
                        WorthQueryManagedIndexStop::ForeignNode,
                    )
                })?;
            let source =
                WorthQueryManagedIndexSourceRows::<S, I>::new(image, session, control, *execution);
            self.select_candidates(execution, frame, control, &source, &probe, nodes)
        })
    }
    fn fold(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        image: source_rows::SourceImageView<'_>,
        nodes: &(dyn Any + Send + Sync),
        rows: &index_fold::IndexRows<'_, S, I>,
        output: &mut dyn Any,
    ) -> Result<(), WorthQueryManagedIndexWorkDenial> {
        fold::read(self, execution, image, nodes, rows, output)
    }

    fn historical_candidate_relevant(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        before: source_rows::SourceImageView<'_>,
        after: source_rows::SourceImageView<'_>,
        probe: &worth_foundational::facade::AspectValue,
        material: &worth_relational::facade::history::RelationalAuthoredManagedSourceMaterial,
    ) -> Result<bool, WorthQueryManagedIndexWorkDenial> {
        history::relevant(self, execution, before, after, probe, material)
    }
    fn update(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        before: source_rows::SourceImageView<'_>,
        after: source_rows::SourceImageView<'_>,
        changes: &[WorthQueryManagedIndexSourceChange],
        nodes: &(dyn Any + Send + Sync),
    ) -> Result<Arc<dyn Any + Send + Sync>, WorthQueryManagedIndexWorkDenial> {
        decoded_provider(execution, after.bindings, |control, decode| {
            let source_control = after
                .source_budget
                .map(|budget| control.under_source(budget));
            let control = source_control.as_ref().unwrap_or(control);
            let retained = nodes
                .downcast_ref::<node_backing::ProviderNodeBacking<S, I, P>>()
                .ok_or_else(|| control.refuse(WorthQueryManagedIndexStop::ForeignNode))?;
            let before =
                WorthQueryManagedIndexSourceRows::<S, I>::new(before, decode, control, *execution);
            let after =
                WorthQueryManagedIndexSourceRows::<S, I>::new(after, decode, control, *execution);
            let proposed_capacity = provider_result(
                execution,
                control,
                self.provider.node_capacity(after.len(), control),
            )?;
            // Old live nodes can coexist with the provider's proposed nodes
            // until the edit retires them. This bounds live nodes, not sparse
            // ordinals; pages are shared and storage is admitted on each write.
            let capacity = retained
                .nodes
                .len()
                .checked_add(proposed_capacity)
                .ok_or_else(|| control.refuse(WorthQueryManagedIndexStop::CapacityOverflow))?;
            let mut writer = retained
                .nodes
                .edit(*execution, capacity, after.len(), control)?;
            if let Some(previous) = retained.structure.as_ref() {
                writer.track_changes(previous);
            }
            execution.record_work(WorkLedgerEvent::ManagedIndexUpdated, I::NAME);
            let root = provider_result(
                execution,
                control,
                self.provider.update(
                    &before,
                    &after,
                    changes,
                    retained.nodes.root(),
                    &mut writer,
                    control,
                ),
            )?;
            before.check()?;
            after.check()?;
            let mut nodes = writer.seal(execution, root)?;
            let structure = match (I::STRUCTURE, retained.structure.as_ref()) {
                (worth_query_declaration::facade::application_query::ApplicationManagedIndexSourceStructure::Opaque, None) => None,
                (worth_query_declaration::facade::application_query::ApplicationManagedIndexSourceStructure::BinarySourceTree, Some(previous)) => super::source_structure::qualify(execution, self.provider.as_ref(), &after, &mut nodes,
                    super::source_structure::Step::Warm { before: previous, changes }, control)?,
                _ => return Err(control.refuse(WorthQueryManagedIndexStop::SourceStructureIncomplete).into()),
            };
            node_backing::retain::<S, I, P>(execution, nodes, structure).map_err(Into::into)
        })
    }
}
