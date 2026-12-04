//! Actual admitted operation scope is the only ordinary component issuance entrance.
use super::super::WorthQueryInvariantProjectionComponent;
use super::*;
use crate::domain_computation::primary_graph::{
    aggregate_observation::{AggregateObservation, AggregateSelection},
    component_selection::{ComponentSelection, ComponentSelectionSubject},
    schema_layout::ComponentSetBinding,
    source_facts::SourceFacts,
};
use std::collections::BTreeSet;
use worth_query_declaration::facade::application_schema::{
    ApplicationComponentSetRef, ApplicationOperationMarkerIdentity,
};
use worth_query_execution_contracts::facade::WorthQueryInvariantProjectionTraversalDenial as Denial;
use worth_query_execution_contracts::facade::WorthQueryInvariantProjectionTraversalDenialKind as Kind;
use worth_query_installation::facade::{
    WorthQueryOperationComponentReadScope, WorthQueryOperationGraphReadScope,
};
use worth_relational::facade::{identity::EntityId, runtime::RelationalPinnedRead};
pub mod paths;
pub mod public_reads;
pub mod selection;

impl<
        Schema: ApplicationSchema,
        Operation: ApplicationOperationMarkerIdentity<Schema>,
        const MUTABLE: bool,
    > WorthQueryApplicationOperationInvariantProjectionReader<'_, '_, Schema, Operation, MUTABLE>
{
    pub(super) fn component_scope<Set, Entity, Space>(
        &self,
        set: ApplicationComponentSetRef<Schema, Set, Entity, Space>,
    ) -> Result<
        (
            WorthQueryOperationComponentReadScope,
            ComponentSetBinding,
            EntityId,
        ),
        Denial,
    > {
        let denied = || Denial::new(Kind::UndeclaredDecisionTarget, set.name());
        self.admission_identity.ok_or_else(denied)?;
        let root = self.admitted_root.as_ref().ok_or_else(denied)?;
        let contracts = self.admitted_contracts.as_ref().ok_or_else(denied)?;
        let layout = self
            .reader
            .layout
            .component_set(set.name())
            .filter(|layout| layout.member.as_ref() == set.member())
            .ok_or_else(denied)?
            .clone();
        let scope = contracts
            .graph_reads()
            .roles()
            .iter()
            .flat_map(|role| role.read_scopes())
            .find_map(|scope| match scope {
                WorthQueryOperationGraphReadScope::Components(scope)
                    if scope.schema() == self.binding_identity
                        && scope.meaning().operation() == Operation::IDENTIFIER
                        && scope.meaning().set() == set.name()
                        && scope.meaning().member() == set.member()
                        && scope.meaning().root() == root.name.as_ref()
                        && self.reader.layout.entity_kind(&root.name) == Some(root.kind) =>
                {
                    Some(scope.clone())
                }
                _ => None,
            })
            .ok_or_else(denied)?;
        Ok((scope, layout, root.entity))
    }
    fn select_component_answer<Set: OperationReads<Operation>, Entity>(
        &mut self,
        set: ApplicationComponentSetRef<Schema, Set, Entity>,
        member: Option<&WorthQueryInvariantEntityIdentity<Schema, Entity>>,
    ) -> Result<
        (
            Vec<WorthQueryInvariantProjectionComponent<Schema, Set, Entity>>,
            Arc<ComponentSelection>,
        ),
        Denial,
    > {
        let (scope, _, root) = self.component_scope(set)?;
        let layout = self.reader.component_layout(set)?;
        if member.is_some_and(|member| {
            !self.reader.identity_is_local(member, set.member())
                || member.kind != layout.member_kind
        }) {
            return Err(Denial::new(Kind::ForeignIdentity, set.name()));
        }
        let execution = *self.reader.execution;
        let result=execution.run_native_with_checkpoint(|context| {
            let pin=self.component_pin(set.name())?;
            AggregateObservation::checkpoint(context).map_err(|cause|self.reader.walk_stop(cause,set.name()))?;
            if !layout.admits_schema(pin.schema()) { return Err(Denial::new(Kind::AggregateDefinitionUnavailable,set.name())); }
            let allocation=crate::domain_computation::primary_graph::source_facts::SourceFactsAllocation::open(&execution).map_err(|cause|self.reader.walk_stop(cause,set.name()))?;
            let (aggregates,facts)=self.collect_component_selection(&scope,&layout,root,member.map(|m|m.entity_id),&pin,context,set.name(),&allocation)?;
            let mut answer=Vec::new();
            answer.try_reserve_exact(aggregates.len()).map_err(|_|self.reader.walk_stop(worth_relational::facade::transactions::RelationalExecutionDenialCause::AllocationFailed,set.name()))?;
            crate::domain_computation::primary_graph::component_selection::storage::body(&execution,&allocation).map_err(|cause|self.reader.walk_stop(cause,set.name()))?;
            let body=Arc::new(ComponentSelection::new(scope,layout.clone(),root,member.map_or(ComponentSelectionSubject::Census,|m|ComponentSelectionSubject::Of(m.entity_id)),self.reader.native.origin(self.reader.snapshot).retained(),aggregates,facts,allocation,||AggregateObservation::checkpoint(context)).map_err(|cause|self.reader.walk_stop(cause,set.name()))?.ok_or_else(||Denial::new(Kind::ForeignIdentity,set.name()))?);
            for aggregate in body.physical_aggregates().ok_or_else(|| Denial::new(Kind::InvalidComponent, set.name()))? { answer.push(WorthQueryInvariantProjectionComponent::new(Arc::clone(aggregate),&layout,self.reader.binding_identity.clone(),self.reader.authority_identity,self.reader.native.candidate_identity().map(|id|id.qualification())).with_selection(Arc::clone(&body))); }
            Ok((answer,body))
        });
        match (&result, self.reader.native.footprint()) {
            (Ok((Ok((_, body)), _)), Some(recorder)) => recorder.component(body),
            // A refused selection retains none of what it saw.
            (_, Some(recorder)) => recorder.untracked(),
            (_, None) => {}
        }
        match result {
            Ok((answer, _)) => answer,
            Err(stop) => Err(self.reader.walk_stop(stop.into(), set.name())),
        }
    }
    /// A pin for a component selection, whose answer records its whole support.
    fn component_pin(&mut self, subject: &str) -> Result<RelationalPinnedRead<()>, Denial> {
        self.reader
            .native
            .pin_recorded(self.reader.snapshot, self.reader.execution)
            .map_err(|stop| match stop {
                worth_relational::facade::runtime::RelationalPinnedReadAdmissionDenial::Request(
                    stop,
                ) => self.reader.walk_stop(stop, subject),
                _ => Denial::new(Kind::EndpointUnavailable, subject),
            })
    }
}
