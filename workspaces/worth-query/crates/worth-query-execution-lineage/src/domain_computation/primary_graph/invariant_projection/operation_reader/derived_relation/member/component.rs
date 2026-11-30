//! A decision retains source support and the actual persistent Native cohort.
use super::*;
use crate::domain_computation::primary_graph::{
    aggregate_identity::WorthQueryAggregateIdentity as Identity,
    aggregate_observation::AggregateObservation,
    component_selection::acquisition::observe_coupling, component_selection::ComponentSelection,
};
use worth_query_declaration::facade::application_schema::ApplicationComponentSetRef;
use worth_query_installation::facade::WorthQueryOperationGraphReadScope;
use worth_relational::facade::runtime::RelationalAdjacencyDirection;

/// Read-only logical cohort; it never supplies a writable Entity target.
pub struct WorthQueryInvariantGraphComponent<S, Set, M> {
    members: Vec<WorthQueryInvariantGraphMember<S, M>>,
    identity: Identity<S, Set>,
    _selection: Option<Arc<ComponentSelection>>,
    _aggregate: Option<Arc<AggregateObservation<Key>>>,
    _allocation: Arc<crate::domain_computation::primary_graph::source_facts::SourceFactsAllocation>,
}
impl<S, Set, M> WorthQueryInvariantGraphComponent<S, Set, M> {
    pub fn from_projection(
        members: Vec<WorthQueryInvariantGraphMember<S, M>>,
        aggregate: Arc<AggregateObservation<Key>>,
        binding: worth_query_installation::facade::ApplicationSchemaBindingIdentity,
        allocation: Arc<
            crate::domain_computation::primary_graph::source_facts::SourceFactsAllocation,
        >,
    ) -> Self {
        Self {
            identity: Identity::from_component_read(aggregate.native(), binding),
            members,
            _selection: None,
            _aggregate: Some(aggregate),
            _allocation: allocation,
        }
    }
    /// Members in the retained Native cohort's canonical member-key order.
    /// The first member is the anchor of that retained cohort; display labels
    /// do not define this ordering.
    pub fn members(&self) -> &[WorthQueryInvariantGraphMember<S, M>] {
        &self.members
    }
    pub fn identity(&self) -> &Identity<S, Set> {
        &self.identity
    }
    pub fn len(&self) -> usize {
        self.members.len()
    }
    pub fn is_empty(&self) -> bool {
        false
    }
}
impl<S: ApplicationSchema, O: ApplicationOperationMarkerIdentity<S>, const MUTABLE: bool>
    WorthQueryApplicationOperationInvariantProjectionReader<'_, '_, S, O, MUTABLE>
{
    /// Component selection and derived source reads require separate installed grants.
    ///
    /// ```
    /// use worth_query_execution_lineage::facade::primary_graph::{
    ///     ordinary_read::projection::InspectProjectionReader, WorthQueryInvariantGraphMember,
    /// };
    /// use worth_query_declaration::facade::application_schema::{
    ///     ApplicationSchema, ApplicationOperationMarkerIdentity, ApplicationComponentSetRef,
    ///     ApplicationDerivedRelationRef, OperationReads,
    /// };
    /// fn inspect<S: ApplicationSchema, O: ApplicationOperationMarkerIdentity<S>,
    ///     Set: OperationReads<O>, R: OperationReads<O>, M, Space>(
    ///     reader: &mut InspectProjectionReader<'_, '_, S, O>,
    ///     set: ApplicationComponentSetRef<S, Set, M, Space>,
    ///     edge: ApplicationDerivedRelationRef<S, R, M, M>,
    ///     member: &WorthQueryInvariantGraphMember<S, M>,
    /// ) {
    ///     let _ = reader.decision_graph_component_of(set, edge, member);
    /// }
    /// ```
    ///
    /// ```compile_fail,E0277
    /// use worth_query_execution_lineage::facade::primary_graph::{
    ///     WorthQueryApplicationOperationInvariantProjectionReader as Reader,
    ///     WorthQueryInvariantGraphMember as Member,
    /// };
    /// use worth_query_declaration::facade::application_schema::{
    ///     ApplicationSchema, ApplicationOperationMarkerIdentity, ApplicationComponentSetRef,
    ///     ApplicationDerivedRelationRef, OperationReads,
    /// };
    /// fn edge_only<S: ApplicationSchema, O: ApplicationOperationMarkerIdentity<S>, R: OperationReads<O>, M>(
    ///     reader: &mut Reader<'_, '_, S, O>,
    ///     set: ApplicationComponentSetRef<S, (), M>,
    ///     edge: ApplicationDerivedRelationRef<S, R, M, M>,
    ///     member: &Member<S, M>,
    /// ) {
    ///     let _ = reader.decision_graph_component_of(set, edge, member);
    /// }
    /// ```
    pub fn decision_graph_component_of<Set: OperationReads<O>, R: OperationReads<O>, M, Space>(
        &mut self,
        set: ApplicationComponentSetRef<S, Set, M, Space>,
        relation: ApplicationDerivedRelationRef<S, R, M, M>,
        member: &WorthQueryInvariantGraphMember<S, M>,
    ) -> Result<WorthQueryInvariantGraphComponent<S, Set, M>, Denial> {
        let result = (|| {
            let denied = || Denial::new(Kind::UndeclaredDecisionTarget, set.name());
            let (from, to) = self.derived_member_domains(relation)?;
            if from != to {
                return Err(denied());
            }
            self.check_derived_member(member, &from)?;
            let (component_scope, layout, root) = self.component_scope(set)?;
            let source = self
                .reader
                .layout
                .derived_relation(relation.name())
                .ok_or_else(denied)?
                .handle
                .clone();
            if layout.source.as_ref() != Some(&source)
                || layout.member.as_ref() != set.member_selector().name()
                || self
                    .reader
                    .layout
                    .member_binding(set.member_selector())
                    .as_ref()
                    != Some(&from)
            {
                return Err(denied());
            }
            let admission = self.admission_identity.ok_or_else(denied)?;
            let contracts = self.admitted_contracts.clone().ok_or_else(denied)?;
            let scope = contracts
                .graph_reads()
                .roles()
                .iter()
                .flat_map(|role| role.read_scopes())
                .find_map(|scope| match scope {
                    WorthQueryOperationGraphReadScope::DerivedSource(scope)
                        if scope.schema() == self.binding_identity
                            && scope.relation() == relation.name() =>
                    {
                        Some(scope)
                    }
                    _ => None,
                })
                .ok_or_else(denied)?;
            self.admit_derived_sources(relation)?;
            let allocation = crate::domain_computation::primary_graph::source_facts::SourceFactsAllocation::open(self.reader.execution).map_err(|cause|self.reader.walk_stop(cause,set.name()))?;
            let pin=self.reader.native.pin_recorded(self.reader.snapshot, self.reader.execution).map_err(|cause|match cause {
                worth_relational::facade::runtime::RelationalPinnedReadAdmissionDenial::Request(stop)=>self.reader.walk_stop(stop,set.name()),
                _=>Denial::new(Kind::EndpointUnavailable,set.name()),
            })?;
            let execution = *self.reader.execution;
            let acquired=execution.run_native_with_checkpoint(|context|{
                AggregateObservation::checkpoint(context).map_err(|cause|self.reader.walk_stop(cause,set.name()))?;
                if !layout.admits_schema(pin.schema()) {return Err(denied());}
                crate::domain_computation::primary_graph::component_selection::storage::aggregate::<Key>(&execution,&allocation,set.name()).map_err(|cause|self.reader.walk_stop(cause,set.name()))?;
                let aggregate=self.reader.read_member_aggregate_identity(&pin,layout.member_kind,layout.definition,member.key.clone(),set.name(),&allocation)?;
                let witness = aggregate.native().touched_witness()
                    .ok_or_else(|| Denial::new(Kind::InvalidComponent, set.name()))?;
                self.reader.admit_aggregate_entities(&aggregate, context, set.name())?;
                let maximum_work_units = usize::try_from(aggregate.native().work_units()).ok()
                    .and_then(|units| units.checked_add(1))
                    .ok_or_else(|| self.reader.walk_stop(Cause::WorkCounterOverflow, set.name()))?;
                self.record_derived_support(
                    relation.name(),
                    witness.touched_entities.iter().map(|&(entity, revision)| (entity, revision.kind)),
                    witness.touched_adjacencies.iter().map(|&(anchor, direction, revision)| {
                        (anchor, revision.relation_kind, match direction {
                            RelationalAdjacencyDirection::Outgoing => Direction::Outgoing,
                            RelationalAdjacencyDirection::Incoming => Direction::Incoming,
                        })
                    }),
                    maximum_work_units,
                )?;
                let facts = observe_coupling(&execution, &allocation, &aggregate, context)
                    .map_err(|stop| self.component_source_denial(stop, set.name()))?;
                let mut aggregates=crate::domain_computation::primary_graph::component_selection::storage::vector(&execution,&allocation,1).map_err(|cause|self.reader.walk_stop(cause,set.name()))?;
                aggregates.push(Arc::clone(&aggregate));
                let capacity = aggregate.native().len().checked_add(1)
                    .ok_or_else(|| self.reader.walk_stop(Cause::ChargedBytesOverflow, set.name()))?;
                let mut source_facts=crate::domain_computation::primary_graph::component_selection::storage::vector(&execution,&allocation,capacity).map_err(|cause|self.reader.walk_stop(cause,set.name()))?;
                use crate::domain_computation::primary_graph::root_path_selection::RootPathOrientation;
                for key in aggregate.native().members() {
                    let mut visible = self.select_component_paths(
                        &component_scope,
                        key.carrier(),
                        RootPathOrientation::ReverseWitness { required_root: root },
                        false,
                        &pin,
                        set.name(),
                        &allocation,
                    )?;
                    source_facts.push(visible.roots.remove(&root)
                        .ok_or_else(|| Denial::new(Kind::ComponentOutsideScope, set.name()))?);
                }
                source_facts.push(facts);
                allocation.claim(&execution,u64::try_from(scope.relation().len()).map_err(|_|self.reader.walk_stop(Cause::ChargedBytesOverflow,set.name()))?).map_err(|cause|self.reader.walk_stop(cause,set.name()))?;
                crate::domain_computation::primary_graph::component_selection::storage::body(&execution,&allocation).map_err(|cause|self.reader.walk_stop(cause,set.name()))?;
                let selection=Arc::new(ComponentSelection::from_derived(component_scope,scope,layout.clone(),root,member.key.clone(),self.reader.native.origin(self.reader.snapshot).retained(),aggregates,source_facts,allocation.clone(),||AggregateObservation::checkpoint(context)).map_err(|cause|self.reader.walk_stop(cause,set.name()))?.ok_or_else(denied)?);
                if let Some(recorder) = self.reader.native.footprint() {
                    recorder.component(&selection);
                }
                self.decision_facts.record_component(&selection,admission,Arc::clone(&contracts),self.reader.authority_identity,context).map_err(|error|match error {
                    crate::domain_computation::primary_graph::invariant_projection::operation_reader::decision_reads::structural_walks::WalkRecordDenial::Execution(cause)=>self.reader.walk_stop(cause,set.name()),
                    _=>Denial::new(Kind::ForeignIdentity,set.name()),
                })?;
                Ok((aggregate,selection,allocation.clone()))
            });
            let (aggregate, selection, allocation) = match acquired {
                Ok((answer, _)) => answer?,
                Err(stop) => return Err(self.reader.walk_stop(stop.into(), set.name())),
            };
            let result =
                crate::domain_computation::primary_graph::component_selection::storage::vector(
                    self.reader.execution,
                    &allocation,
                    aggregate.native().len(),
                )
                .map_err(|cause| self.reader.walk_stop(cause, set.name()))?;
            let members = crate::domain_computation::primary_graph::invariant_projection::graph_member::materialize_cohort(
                result,
                aggregate.native().members(),
                |key| {
                    self.reader.execution.check_live()
                        .map_err(|stop| self.reader.walk_stop(stop.into(), set.name()))?;
                    WorthQueryInvariantGraphMember::from_aggregate(
                        self.reader, key, &from, &aggregate, &allocation,
                    )
                },
            )?;
            self.reader
                .execution
                .check_live()
                .map_err(|stop| self.reader.walk_stop(stop.into(), set.name()))?;
            Ok(WorthQueryInvariantGraphComponent {
                identity: Identity::from_component_read(
                    aggregate.native(),
                    self.binding_identity.clone(),
                ),
                members,
                _selection: Some(selection),
                _aggregate: None,
                _allocation: allocation,
            })
        })();
        if result.is_err() {
            self.reader.native.untracked();
            self.decision_facts.fail_component();
            self.fail_member(member);
        }
        result
    }
}
