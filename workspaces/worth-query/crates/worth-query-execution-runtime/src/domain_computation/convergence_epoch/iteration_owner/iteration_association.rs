//! The epoch and provider authority that accompany every managed iteration phase.

use std::sync::Arc;
use worth_query_installation::facade::WorthQueryInstalledGraphParticipationAuthority;

use super::super::WorthQueryConvergenceDomainProvider;
use super::core::WorthQueryConvergenceEpochCore;
use crate::domain_computation::managed_run::execution_lane::ExecutionLane;

pub struct IterationAssociation<Managed, Lane: ExecutionLane> {
    pub(super) core: WorthQueryConvergenceEpochCore,
    pub(super) graph: WorthQueryInstalledGraphParticipationAuthority,
    pub(super) provider: Arc<dyn WorthQueryConvergenceDomainProvider>,
    pub(super) stage_identity: Lane::EvidenceStage,
    pub(super) managed: Managed,
}

pub(super) struct IterationContext<Lane: ExecutionLane> {
    pub(super) core: WorthQueryConvergenceEpochCore,
    graph: WorthQueryInstalledGraphParticipationAuthority,
    provider: Arc<dyn WorthQueryConvergenceDomainProvider>,
    stage_identity: Lane::EvidenceStage,
}

impl<Managed, Lane: ExecutionLane> IterationAssociation<Managed, Lane> {
    pub(super) fn split(self) -> (IterationContext<Lane>, Managed) {
        let Self {
            core,
            graph,
            provider,
            stage_identity,
            managed,
        } = self;
        (
            IterationContext {
                core,
                graph,
                provider,
                stage_identity,
            },
            managed,
        )
    }

    pub(super) fn map<Next>(
        self,
        transfer: impl FnOnce(Managed) -> Next,
    ) -> IterationAssociation<Next, Lane> {
        let (context, managed) = self.split();
        context.associate(transfer(managed))
    }

    pub(super) fn epoch_identity(&self) -> &str {
        self.core.identity()
    }

    pub(super) fn logical_run_identity(&self) -> &str {
        self.core.logical_run_identity()
    }

    pub(super) fn graph_authority_identity(&self) -> &str {
        self.graph.authority_identity()
    }
}

impl<Lane: ExecutionLane> IterationContext<Lane> {
    pub(super) fn associate<Managed>(
        self,
        managed: Managed,
    ) -> IterationAssociation<Managed, Lane> {
        let Self {
            core,
            graph,
            provider,
            stage_identity,
        } = self;
        IterationAssociation {
            core,
            graph,
            provider,
            stage_identity,
            managed,
        }
    }
}
