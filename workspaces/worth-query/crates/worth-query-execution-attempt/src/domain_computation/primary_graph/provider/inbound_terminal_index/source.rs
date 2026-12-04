//! Canonical completion protection retains its actual live or readmitted source.
use super::*;
use crate::domain_computation::primary_graph::provider::home_retirement_denial::WorthQueryAttemptHomeRetirementDenial as Denial;
use std::sync::Arc;
use worth_query_execution_contracts::facade::WorthQueryInboundTerminalIndexDenial;
use worth_runtime_world::facade::WorldObservedHomePublication;

pub enum InboundTerminalSource {
    Performed {
        protection: RuntimeWorldPerformedPublicationProtection,
        incarnation: ProductBranchIncarnation,
    },
    Readmitted {
        world: WorldObservedHomePublication,
        entity: worth_relational::facade::identity::EntityId,
    },
}
impl InboundTerminalSource {
    pub fn incarnation(&self) -> ProductBranchIncarnation {
        match self {
            Self::Performed { incarnation, .. } => *incarnation,
            Self::Readmitted { world, .. } => world.product_incarnation(),
        }
    }
    pub fn commit_identity(&self) -> &CompositeCommitIdentity {
        match self {
            Self::Performed { protection, .. } => protection.commit_identity(),
            Self::Readmitted { world, .. } => world.composite_commit(),
        }
    }
}
impl WorthQueryInboundTerminalIndex {
    pub fn advance_source_retirement(
        &mut self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<
        crate::domain_computation::primary_graph::WorthQueryOperationHomeRetirementProgress,
        crate::domain_computation::primary_graph::provider::home_retirement_denial::WorthQueryAttemptHomeRetirementDenial,
    >{
        use crate::domain_computation::primary_graph::WorthQueryOperationHomeRetirementProgress as Progress;
        request.consult().map_err(Denial::Execution)?;
        let state = self.state.get_mut().unwrap_or_else(|p| p.into_inner());
        state.rebuilding = None;
        if state.protected.pop_first().is_some() {
            Ok(Progress::Advanced)
        } else {
            Ok(Progress::Complete)
        }
    }
    pub(super) fn retain_readmitted(
        &self,
        sealed: WorthQueryCanonicalInboundCompletion,
        world: WorldObservedHomePublication,
        entity: worth_relational::facade::identity::EntityId,
    ) -> Result<(), WorthQueryInboundTerminalIndexDenial> {
        self.retain_reconstructed(sealed, InboundTerminalSource::Readmitted { world, entity })
    }

    pub(super) fn retain_reconstructed(
        &self,
        sealed: WorthQueryCanonicalInboundCompletion,
        source: InboundTerminalSource,
    ) -> Result<(), WorthQueryInboundTerminalIndexDenial> {
        use worth_query_execution_contracts::facade::WorthQueryInboundTerminalIndexDenial as Denial;
        if source.commit_identity() != sealed.completion_world_commit() {
            return Err(Denial::WorldPairMismatch);
        }
        if let InboundTerminalSource::Readmitted { world, .. } = &source
            && (world.publication_attempt() != sealed.completion_attempt()
                || world.native_receipt() != &sealed.completion_relational_commit)
        {
            return Err(Denial::WorldPairMismatch);
        }
        let mut state = self.state.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(existing) = state.protected.get(sealed.correlation()) {
            return if existing.commit_identity() == sealed.completion_world_commit() {
                Ok(())
            } else {
                Err(Denial::WorldPairMismatch)
            };
        }
        if let Some(derived) = &mut state.derived {
            derived.insert(sealed.correlation, sealed.clone());
        }
        state.protected.insert(sealed.correlation, Arc::new(source));
        state.generation = state.generation.wrapping_add(1);
        state.rebuilding = None;
        Ok(())
    }
}

pub struct InboundTerminalSourcePage {
    pub generation: u64,
    pub sources: Vec<(
        ExternalEffectCorrelationIdentity,
        Arc<InboundTerminalSource>,
    )>,
    pub next: Option<ExternalEffectCorrelationIdentity>,
}
