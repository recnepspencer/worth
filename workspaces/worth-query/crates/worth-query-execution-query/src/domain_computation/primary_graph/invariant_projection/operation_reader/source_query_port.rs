//! `SourceQueryReaderPort` implementation for `SourceQueryReaderAccess`.

use std::sync::Arc;
use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;

use worth_query_execution_lineage::facade::ports::{
    AppliedOutputsSelection, SettledUpstreamRoster, SourceQueryReaderPort,
};
use worth_query_installation::facade::{ApplicationSchema, InstalledOperationView};
use worth_relational::facade::{
    identity::EntityId,
    mvcc::{RelationalPredecessorInput, RelationalRequiredOutputPublication},
    runtime::{
        PositionedRelationalSnapshot, RelationalAppliedCandidateReadIdentity, RelationalPinnedRead,
        RelationalRuntime,
    },
};

use crate::domain_computation::primary_graph::application_attempt::SourceReadAuthorization;
use crate::domain_computation::primary_graph::application_contribution::{
    producer::observation_reads::{
        ObservationComponents, WorthQueryProducerObservationReadDenial as Denial,
    },
    QualifiedOutputSource,
};
use crate::domain_computation::primary_graph::application_query::output_source_observation::SourceQueryReaderAccess;
use crate::domain_computation::primary_graph::WorthQueryCurrentOutputDenial;

impl<S: ApplicationSchema + 'static> SourceQueryReaderPort<S> for SourceQueryReaderAccess<'_, S> {
    fn refuses_output_search(&self, kind: &str) -> bool {
        self.refuses_upstream_read(!self.fresh_output_kinds.contains(kind))
    }

    fn refuses_output_entity_read(&self, kind: &str, entity: EntityId) -> bool {
        self.refuses_upstream_read(self.upstream_entity_allowed(kind, entity))
    }

    fn refuses_output_adjacency(
        &self,
        anchor_kind: &str,
        anchor: EntityId,
        related_kind: &str,
    ) -> bool {
        self.refuses_upstream_read(self.upstream_adjacency_allowed(
            anchor_kind,
            anchor,
            related_kind,
        ))
    }

    fn requires_settled_upstream(&self) -> bool {
        self.settled_upstream.borrow().family.is_some()
    }

    fn check_settled_upstream_route(&self, family: &str, scope: EntityId) -> bool {
        self.settlement_route_allowed(family, scope)
    }

    fn admit_settled_upstream_roster(
        &self,
        family: &str,
        scope: EntityId,
        roster: SettledUpstreamRoster,
    ) {
        self.retain_upstream_roster(family, scope, roster);
    }

    fn clean_upstream_roster(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        family: &str,
        scope: EntityId,
        pin: &RelationalPinnedRead<RelationalAppliedCandidateReadIdentity>,
    ) -> Result<Option<SettledUpstreamRoster>, WorthQueryCurrentOutputDenial> {
        self.verified_upstream_roster(execution, family, scope, pin)
    }

    fn applied_outputs(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        binding_identity: &worth_query_installation::facade::ApplicationSchemaBindingIdentity,
        family: &'static str,
        producer: EntityId,
        settled_only: bool,
        pin: &RelationalPinnedRead<RelationalAppliedCandidateReadIdentity>,
    ) -> Result<AppliedOutputsSelection, WorthQueryCurrentOutputDenial> {
        let Some(participants) = self.applied_participants else {
            return Ok(AppliedOutputsSelection {
                replaced: Vec::new(),
                outputs: Vec::new(),
                upstream: None,
            });
        };
        let found = self.application.primary_provider.applied_outputs(
            execution,
            binding_identity,
            family,
            producer,
            participants,
            settled_only,
            pin,
        )?;
        Ok(AppliedOutputsSelection {
            replaced: found.replaced,
            outputs: found.outputs,
            upstream: found.upstream,
        })
    }

    fn with_committed_runtime_dyn(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        visit: &mut dyn FnMut(&RelationalRuntime),
    ) {
        self.application
            .primary_provider
            .graph_ref()
            .with_runtime(execution, |native| visit(native));
    }

    fn applied_source_publication(
        &self,
    ) -> Option<(&QualifiedOutputSource, &PositionedRelationalSnapshot)> {
        self.applied_source_publication
            .as_ref()
            .map(|loan| (&loan.source, &loan.selected))
    }

    fn observation_control(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        native: &RelationalRuntime,
    ) -> Result<(), Denial> {
        SourceQueryReaderAccess::observation_control(self, execution, native)
    }

    fn record_observation_failure(&self, cause: &Denial) {
        SourceQueryReaderAccess::record_observation_failure(self, cause);
    }

    fn authorize_observation_view(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        native: &RelationalRuntime,
        installed_view: InstalledOperationView<'_>,
    ) -> Result<Arc<SourceReadAuthorization>, Denial> {
        self.authorize_observation_view(execution, native, installed_view)
    }

    fn select_predecessor_input(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        native: &RelationalRuntime,
        scope: EntityId,
        partition: [u8; 32],
    ) -> Result<
        (
            RelationalRequiredOutputPublication,
            RelationalPredecessorInput,
        ),
        Denial,
    > {
        self.select_predecessor_input(execution, native, scope, partition)
    }

    fn retain_applied_group_read(&self, scheme: &str) -> Option<bool> {
        let (candidate, participants) = (self.applied_managed_sources?, self.applied_participants?);
        let claimed = candidate.claims_group_scheme(scheme);
        if !claimed {
            participants.retain_group_read(scheme);
        }
        Some(claimed)
    }

    fn with_applied_candidate_names(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        candidate: &RelationalAppliedCandidateReadIdentity,
        read: &mut dyn FnMut(&dyn worth_relational::facade::runtime::CustomInvariantNameSource),
    ) -> Result<(), worth_relational::facade::runtime::CustomInvariantNameReadDenial> {
        SourceQueryReaderAccess::with_applied_candidate_names(self, execution, candidate, read)
    }

    fn retain_applied_pending_read(
        &self,
        read: worth_query_execution_contracts::facade::PendingNameRead,
    ) -> bool {
        let Some(participants) = self.applied_participants else {
            return false;
        };
        participants.retain_pending_name_read(read);
        true
    }

    fn observation_components(&self) -> ObservationComponents<'_, S> {
        self.observation_components()
    }
}
