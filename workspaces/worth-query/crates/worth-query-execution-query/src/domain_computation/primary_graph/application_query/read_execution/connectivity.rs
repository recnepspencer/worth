//! Acquire the disclosed vertices reachable from one requested root.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;

use worth_execution::ExecutionRequest;
use worth_query_declaration::facade::application_query::{
    ApplicationQueryRootPathSourceKind, ApplicationQueryRootPathTraversal, RelationDirection,
};
use worth_query_execution_contracts::facade::{RootPathOrientation, SourceFactReadDenial};
use worth_query_installation::facade::WorthQueryInstalledGraphRelation;
use worth_relational::facade::{
    identity::EntityId,
    inspection::ConnectivityInspectionBudget,
    read::PinnedStructuralWalkBudget,
    runtime::{RelationalAdjacencyDirection, RelationalRuntime},
};

use super::super::observed_source::WorthQueryObservedRootSelection;
use super::super::projection::{OwnedProjectionRows, WorthQueryApplicationDisclosedProjectionTree};
use super::read_plan::ReadPlan;
use super::root_selection::{narrowing, path_union, BoundedRootSelection, RootSelectionWork};
use super::{
    finish_selected_root_rows, materialize_result_tree, pin_runtime_read, read_execution_denial,
    relational_read_denial,
    tree_materialization::{MaterializedApplicationResultTree, ResultTreeCollectionSelection},
    RawNonLiveKernelOutcome, ReadInterruption, WorthQueryApplicationReadExecutionDenial as Denial,
    WorthQueryApplicationReadExecutionDenialKind as Kind,
};
use crate::domain_computation::primary_graph::{
    projection_read_origin::ProjectionReadOriginRef,
    root_path_selection::{RootPathReadBasis, RootPathSelectionRequest},
    source_facts::SourceFactsBuilder,
    WorthQueryPrimaryGraphLayout,
};

pub(in crate::domain_computation::primary_graph::application_query) struct RootedWalk<'a> {
    pub root: EntityId,
    pub limits: PinnedStructuralWalkBudget,
    pub budget: &'a ConnectivityInspectionBudget,
}

/// Visit only the directed frontier and prove each candidate's membership
/// against the original scope before reading its projected relations.
pub(in crate::domain_computation::primary_graph::application_query) fn read_rooted_walk(
    runtime: &RelationalRuntime,
    execution: &ExecutionRequest<'_, '_>,
    graph: &WorthQueryPrimaryGraphLayout,
    plan: &ReadPlan<'_>,
    relation: &WorthQueryInstalledGraphRelation,
    walk: RootedWalk<'_>,
    interruption: ReadInterruption<'_>,
) -> Result<Option<RawNonLiveKernelOutcome>, Denial> {
    if !supports_reverse_membership(plan) {
        return Ok(None);
    }
    let runtime = pin_runtime_read(
        runtime,
        execution,
        graph,
        plan,
        &[],
        Kind::PredicateIndexUnavailable,
        None,
    )?;
    let basis = RootPathReadBasis {
        execution,
        runtime: &runtime,
        origin: ProjectionReadOriginRef::Committed(runtime.snapshot()),
        graph,
        projection: runtime
            .project_snapshot(plan.snapshot)
            .ok_or_else(|| plan.snapshot_unavailable_denial())?,
    };
    super::entry_observation::record_kernel_entry(plan.root);
    let (selection, vertices) = WalkAcquisition {
        basis: &basis,
        plan,
        relation,
        work: RootSelectionWork::new(interruption, None),
    }
    .acquire(walk)?;
    let (selection, window) = narrowing::narrow_selected_roots(
        &runtime,
        execution,
        graph,
        plan,
        selection,
        None,
        interruption,
    )?;
    let tree = order_vertices(plan, &selection.candidates, vertices, interruption)?;
    finish_selected_root_rows(plan, (selection, window), (tree, Vec::new(), false)).map(Some)
}

fn supports_reverse_membership(plan: &ReadPlan<'_>) -> bool {
    let contract = plan.contract;
    // Cohorts, maintained selections and residual membership filters carry
    // additional witnesses belonging to their own root-selection kernels.
    plan.material_source.is_none()
        && !contract.root_paths().is_empty()
        && contract.cardinality() == super::ApplicationQueryCardinality::Many
        && contract.component_selection().is_none()
        && contract.orbit().is_none()
        && contract.managed_index_selection().is_none()
        && contract.predicates().is_empty()
        && contract.related_predicates().is_empty()
        && contract.where_filter().is_none()
        && contract.root_paths().iter().all(|path| {
            path.guards().is_empty()
                && matches!(path.steps(), [step]
                    if step.source_kind() == ApplicationQueryRootPathSourceKind::Stored
                        && step.traversal() == ApplicationQueryRootPathTraversal::OneHop)
        })
}

struct WalkAcquisition<'a, 'execution, 'request> {
    basis: &'a RootPathReadBasis<'a, 'execution, 'request>,
    plan: &'a ReadPlan<'a>,
    relation: &'a WorthQueryInstalledGraphRelation,
    work: RootSelectionWork<'a>,
}

fn order_vertices(
    plan: &ReadPlan<'_>,
    candidates: &[EntityId],
    mut vertices: BTreeMap<EntityId, MaterializedApplicationResultTree>,
    interruption: ReadInterruption<'_>,
) -> Result<MaterializedApplicationResultTree, Denial> {
    let unavailable = || read_execution_denial(Kind::ProjectionUnavailable, plan.name);
    let mut rows = Vec::with_capacity(candidates.len());
    let mut result = MaterializedApplicationResultTree {
        rows: WorthQueryApplicationDisclosedProjectionTree::from_managed(
            OwnedProjectionRows::default(),
        ),
        source_footprints: Vec::with_capacity(candidates.len()),
        projected_records: 0,
        projected_fields: 0,
        reads: Default::default(),
        ordering_comparisons: 0,
        ordered_index_entries_examined: 0,
        relation_predicate_work_units: 0,
        work_units: 0,
        continuation: None,
    };
    for candidate in candidates {
        interruption.checkpoint(plan.name)?;
        let mut projected = vertices.remove(candidate).ok_or_else(unavailable)?;
        rows.extend(
            projected
                .rows
                .take_ordinary_rows()
                .ok_or_else(unavailable)?,
        );
        result.source_footprints.extend(projected.source_footprints);
        result.projected_records = result
            .projected_records
            .saturating_add(projected.projected_records);
        result.projected_fields = result
            .projected_fields
            .saturating_add(projected.projected_fields);
        result.reads = result.reads.combined(projected.reads);
        result.ordering_comparisons = result
            .ordering_comparisons
            .saturating_add(projected.ordering_comparisons);
        result.ordered_index_entries_examined = result
            .ordered_index_entries_examined
            .saturating_add(projected.ordered_index_entries_examined);
        result.relation_predicate_work_units = result
            .relation_predicate_work_units
            .saturating_add(projected.relation_predicate_work_units);
        result.work_units = result.work_units.saturating_add(projected.work_units);
    }
    result.rows = WorthQueryApplicationDisclosedProjectionTree::from_managed(
        OwnedProjectionRows::ordinary(rows),
    );
    Ok(result)
}

impl WalkAcquisition<'_, '_, '_> {
    fn acquire(
        mut self,
        walk: RootedWalk<'_>,
    ) -> Result<
        (
            BoundedRootSelection,
            BTreeMap<EntityId, MaterializedApplicationResultTree>,
        ),
        Denial,
    > {
        let mut visited = BTreeSet::from([walk.root]);
        let mut pending = VecDeque::from([(walk.root, 0usize)]);
        let mut vertices = BTreeMap::new();
        let mut edges = 0usize;
        path_union::prepare_steps(
            self.basis.execution,
            self.plan.contract.root_paths(),
            &mut self.work,
            self.plan.name,
        )?;
        let scope_source = self.scope_membership()?;
        while let Some((candidate, depth)) = pending.pop_front() {
            if !self.is_member(candidate)? {
                continue;
            }
            let source = BTreeMap::from([(candidate, Arc::clone(&scope_source))]);
            let tree = self.project_vertex(candidate, &source)?;
            let Some(vertex) = tree.rows.only() else {
                continue;
            };
            self.admit_vertex(&walk, depth, vertices.len())?;
            if let Some(relation) = vertex.relation(self.relation.slot_type()) {
                edges = edges.saturating_add(relation.rows().len());
                if edges as u64 > walk.budget.max_relations
                    || (vertices.len() + 1).saturating_mul(2).saturating_add(edges) as u64
                        > walk.budget.max_work_units
                {
                    return Err(self.work_denial());
                }
                for child in relation.rows() {
                    self.work.checkpoint(self.plan.name)?;
                    if visited.insert(child.entity_id()) {
                        pending.push_back((child.entity_id(), depth.saturating_add(1)));
                    }
                }
            }
            vertices.insert(candidate, tree);
        }
        Ok((
            BoundedRootSelection {
                candidates: vertices.keys().copied().collect(),
                root_path_source: None,
                result_set_source: Some(scope_source),
                selected_predicate_sources: Vec::new(),
                examined_candidates: self.work.predicate_records_examined,
                ordering_comparisons: 0,
                predicate_work_units: self.work.predicate_work_units,
                work_units: self.work.work_units,
                predicate_index_generation: None,
                reads: self.work.reads,
                root_path_steps: self.work.take_steps(),
            },
            vertices,
        ))
    }

    fn is_member(&mut self, candidate: EntityId) -> Result<bool, Denial> {
        let paths = self.plan.contract.root_paths();
        let selection = path_union::select_paths(
            self.basis,
            self.plan,
            &mut self.work,
            RootPathSelectionRequest {
                paths,
                start: candidate,
                orientation: RootPathOrientation::ReverseWitness {
                    required_root: self.plan.root,
                },
                capture_set: false,
                subject: self.plan.name,
                allocation: self.plan.material_source,
            },
        )?;
        Ok(selection.roots.contains_key(&self.plan.root))
    }

    /// Scope membership depends on the authored adjacency at the scope. The
    /// reverse seek's incidental parents must not become observable evidence.
    fn scope_membership(&mut self) -> Result<Arc<WorthQueryObservedRootSelection>, Denial> {
        let execution = self.basis.execution;
        let name = self.plan.name;
        let stop = |cause| relational_read_denial(cause, name);
        let mut facts = SourceFactsBuilder::default();
        facts
            .observe_entity(execution, self.plan.root)
            .map_err(stop)?;
        for step in self
            .plan
            .contract
            .root_paths()
            .iter()
            .flat_map(|path| path.steps())
        {
            self.work.charge_source_observation(step.relation())?;
            let layout = self.basis.graph.relation(step.relation()).ok_or_else(|| {
                read_execution_denial(Kind::TraversalUnavailable, step.relation())
            })?;
            let direction = match step.direction() {
                RelationDirection::Forward => RelationalAdjacencyDirection::Outgoing,
                RelationDirection::Reverse => RelationalAdjacencyDirection::Incoming,
            };
            facts
                .observe_adjacency(
                    execution,
                    &self.basis.projection,
                    self.plan.root,
                    layout.kind,
                    direction,
                )
                .map_err(|cause| match cause {
                    SourceFactReadDenial::Execution(cause) => stop(cause),
                    SourceFactReadDenial::Unavailable => {
                        read_execution_denial(Kind::ProjectionUnavailable, name)
                    }
                    SourceFactReadDenial::WorkLimitExceeded => self.work_denial(),
                })?;
        }
        path_union::finish_source(execution, facts.finish(execution).map_err(stop)?)
    }

    fn project_vertex(
        &self,
        candidate: EntityId,
        source: &BTreeMap<EntityId, Arc<WorthQueryObservedRootSelection>>,
    ) -> Result<super::tree_materialization::MaterializedApplicationResultTree, Denial> {
        let basis = self.basis;
        let plan = self.plan;
        materialize_result_tree(
            basis.execution,
            basis.runtime,
            plan.snapshot,
            basis.graph,
            plan.contract,
            plan.governance,
            plan.parameters,
            &[candidate],
            &[],
            Some(source),
            ResultTreeCollectionSelection::Complete,
            self.work.interruption,
            None,
            plan.material_source,
        )
    }

    fn admit_vertex(
        &self,
        walk: &RootedWalk<'_>,
        depth: usize,
        admitted: usize,
    ) -> Result<(), Denial> {
        if depth > walk.limits.maximum_depth
            || admitted >= walk.limits.maximum_nodes
            || admitted as u64 >= walk.budget.max_entities
        {
            return Err(self.work_denial());
        }
        if admitted >= self.plan.maximum_result_count {
            return Err(read_execution_denial(
                Kind::ResultLimitExceeded,
                self.plan.name,
            ));
        }
        Ok(())
    }

    fn work_denial(&self) -> Denial {
        read_execution_denial(Kind::WorkLimitExceeded, self.relation.slot_type())
    }
}
