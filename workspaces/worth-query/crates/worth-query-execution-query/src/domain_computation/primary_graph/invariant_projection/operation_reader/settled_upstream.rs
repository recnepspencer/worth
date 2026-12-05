//! Settlement read custody belongs to one producer decision and its proved parents.
use crate::domain_computation::primary_graph::application_query::output_source_observation::SourceQueryReaderAccess;
use crate::domain_computation::primary_graph::{
    application_contribution::producer::observation_reads::WorthQueryProducerObservationReadDenial,
    WorthQueryCurrentOutputDenial, WorthQueryCurrentOutputDenialKind,
};
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_execution_contracts::facade::WorthQueryOperationScopeEntityBinding;
use worth_query_execution_lineage::facade::ports::SettledUpstreamRoster;
use worth_relational::facade::{
    identity::EntityId,
    mvcc::RequiredOutputRolePosture,
    runtime::{RelationalAppliedCandidateReadIdentity, RelationalPinnedRead},
};

impl<S: ApplicationSchema> SourceQueryReaderAccess<'_, S> {
    pub(super) fn upstream_entity_allowed(&self, kind: &str, entity: EntityId) -> bool {
        !self.fresh_output_kinds.contains(kind)
            || self
                .settled_upstream
                .borrow()
                .admitted_upstream_entities
                .contains(&entity)
    }

    pub(super) fn upstream_adjacency_allowed(
        &self,
        anchor_kind: &str,
        anchor: EntityId,
        related_kind: &str,
    ) -> bool {
        if self.fresh_output_kinds.contains(anchor_kind) {
            return self.upstream_entity_allowed(anchor_kind, anchor);
        }
        !self.fresh_output_kinds.contains(related_kind)
            || self
                .settled_upstream
                .borrow()
                .admitted_scopes
                .get(&anchor)
                .is_some_and(|kinds| kinds.contains(related_kind))
    }

    pub(super) fn settlement_route_allowed(&self, family: &str, scope: EntityId) -> bool {
        let permission = self.settled_upstream.borrow();
        let Some(own_family) = permission.family else {
            return false;
        };
        self.applied_source_publication
            .as_ref()
            .is_some_and(|loan| {
                permission.upstream.contains(&family)
                    && (family != own_family
                        || loan.source.address().scope()
                            != WorthQueryOperationScopeEntityBinding::from_entity(scope))
            })
    }

    pub(super) fn retain_upstream_roster(
        &self,
        family: &str,
        scope: EntityId,
        roster: SettledUpstreamRoster,
    ) {
        let mut reads = self.settled_upstream.borrow_mut();
        reads.admitted_upstream_entities.extend(roster.members);
        reads.reservations.extend(roster.reservation);
        reads.admitted_scopes.entry(scope).or_default().extend(
            self.application
                .installed_producers
                .output_entities_for(family),
        );
    }

    pub(super) fn verified_upstream_roster(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        family: &str,
        scope: EntityId,
        pin: &RelationalPinnedRead<RelationalAppliedCandidateReadIdentity>,
    ) -> Result<Option<SettledUpstreamRoster>, WorthQueryCurrentOutputDenial> {
        let Some(participants) = self.applied_participants else {
            return Ok(None);
        };
        let Some(publication) = participants.verified_upstream(execution, family, scope, pin)?
        else {
            return Ok(None);
        };
        let Some(producer) = self
            .application
            .installed_producers
            .entries
            .get(publication.producer())
        else {
            return Ok(None);
        };
        if !producer.declaration.supplies_settled_upstream()
            || publication.is_authored_restoration()
            || publication.is_historical_selection()
        {
            return Ok(None);
        }
        let members = publication
            .members()
            .filter(|(_, _, posture, _)| *posture != RequiredOutputRolePosture::Retire);
        let Some((_, _, _, root)) = publication.members().find(|(role, _, posture, _)| {
            *role == producer.declaration.output_role
                && *posture != RequiredOutputRolePosture::Retire
        }) else {
            return Err(WorthQueryCurrentOutputDenial::new(
                WorthQueryCurrentOutputDenialKind::OutputUnavailable,
                family,
            ));
        };
        SettledUpstreamRoster::collect(execution, root, members.map(|(_, _, _, entity)| entity))
            .map(Some)
            .map_err(|cause| {
                WorthQueryCurrentOutputDenial::new(
                    WorthQueryCurrentOutputDenialKind::ExecutionRequest(cause),
                    family,
                )
            })
    }

    pub(super) fn refuses_upstream_read(&self, allowed: bool) -> bool {
        if !allowed {
            self.record_observation_failure(
                &WorthQueryProducerObservationReadDenial::UndeclaredObservationRead,
            );
        }
        !allowed
    }
}
