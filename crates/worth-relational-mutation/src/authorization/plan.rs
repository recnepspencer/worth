use crate::contracts::identity::data::primitives::KindId;
use crate::contracts::identity::data::record_ids::EntityId;
use crate::contracts::indexes::data::definition::DerivedIndexId;
use worth_relational_branch::internal_port::snapshots::data::SnapshotHandle;

use super::{
    plan_validation::validate_plan, RelationalAuthorizationEntityAnchor,
    RelationalAuthorizationExactAdjacencyConstraint, RelationalAuthorizationFieldConstraint,
    RelationalAuthorizationPlanDenial, RelationalAuthorizationPredicate,
    RelationalAuthorizationRelatedEntityConstraint,
};

pub mod clone_admission;
pub use clone_admission::{
    RelationalAuthorizationPathCloneStop, RelationalAuthorizationPlanAdmissionStop,
};

#[derive(
    Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, serde::Serialize, serde::Deserialize,
)]
pub enum RelationalAuthorizationTraversalDirection {
    Forward,
    Reverse,
}

#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    Eq,
    Ord,
    PartialEq,
    PartialOrd,
    serde::Serialize,
    serde::Deserialize,
)]
pub enum RelationalAuthorizationTraversalMode {
    #[default]
    Single,
    Transitive {
        include_self: bool,
        max_depth: u32,
    },
    All,
}

impl RelationalAuthorizationTraversalMode {
    pub const MAXIMUM_TRANSITIVE_DEPTH: u32 = 64;
}

/// Which end of a point check reads a live step. A compiled plan fixes it
/// where a declared cardinality bounds that end's degree; otherwise the
/// check chooses per evaluation by cost (`Probe`). Every choice reaches the
/// same decision; it only selects which lists are read.
#[derive(Clone, Copy, Debug, Default, Eq, Ord, PartialEq, PartialOrd)]
pub enum RelationalAuthorizationTraversalSide {
    #[default]
    Probe,
    /// Read from the principal's end, along the traversal.
    Forward,
    /// Read from the scope's end, against the traversal.
    Backward,
}

/// One step of a compiled authorization plan: answered by a maintained
/// closure, or read live from a chosen end.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RelationalAuthorizationStepPlan {
    Indexed { index: DerivedIndexId },
    Live { side: RelationalAuthorizationTraversalSide },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RelationalAuthorizationTraversal {
    relation_kind: KindId,
    from_kind: KindId,
    to_kind: KindId,
    direction: RelationalAuthorizationTraversalDirection,
    mode: RelationalAuthorizationTraversalMode,
    /// The maintained closure a transitive step reads instead of walking
    /// its relation. It changes which reads answer the step, never the set
    /// the step reaches.
    reachability_index: Option<DerivedIndexId>,
    side: RelationalAuthorizationTraversalSide,
}

impl RelationalAuthorizationTraversal {
    pub fn new(
        relation_kind: KindId,
        from_kind: KindId,
        to_kind: KindId,
        direction: RelationalAuthorizationTraversalDirection,
    ) -> Self {
        Self::with_mode(
            relation_kind,
            from_kind,
            to_kind,
            direction,
            RelationalAuthorizationTraversalMode::Single,
        )
    }

    pub fn with_mode(
        relation_kind: KindId,
        from_kind: KindId,
        to_kind: KindId,
        direction: RelationalAuthorizationTraversalDirection,
        mode: RelationalAuthorizationTraversalMode,
    ) -> Self {
        Self {
            relation_kind,
            from_kind,
            to_kind,
            direction,
            mode,
            reachability_index: None,
            side: RelationalAuthorizationTraversalSide::Probe,
        }
    }

    /// Fix the end a point check reads this step from.
    pub fn reading_from(mut self, side: RelationalAuthorizationTraversalSide) -> Self {
        self.side = side;
        self
    }

    pub const fn side(&self) -> RelationalAuthorizationTraversalSide {
        self.side
    }

    /// This step as a compiled plan states it.
    pub const fn step_plan(&self) -> RelationalAuthorizationStepPlan {
        match self.reachability_index {
            Some(index) if matches!(self.mode, RelationalAuthorizationTraversalMode::Transitive { .. }) => {
                RelationalAuthorizationStepPlan::Indexed { index }
            }
            _ => RelationalAuthorizationStepPlan::Live { side: self.side },
        }
    }

    /// Answer this transitive step from a maintained reachability closure
    /// over its relation. Plan validation refuses it on any other mode.
    pub fn reading_reachability_index(mut self, index: DerivedIndexId) -> Self {
        self.reachability_index = Some(index);
        self
    }

    pub const fn reachability_index(&self) -> Option<DerivedIndexId> {
        self.reachability_index
    }

    pub const fn relation_kind(&self) -> KindId {
        self.relation_kind
    }

    pub const fn from_kind(&self) -> KindId {
        self.from_kind
    }

    pub const fn to_kind(&self) -> KindId {
        self.to_kind
    }

    pub const fn direction(&self) -> RelationalAuthorizationTraversalDirection {
        self.direction
    }

    pub const fn mode(&self) -> RelationalAuthorizationTraversalMode {
        self.mode
    }

    /// One hop along the same relation, read from the other endpoint.
    pub(crate) fn inverse(&self) -> Self {
        let direction = match self.direction {
            RelationalAuthorizationTraversalDirection::Forward => {
                RelationalAuthorizationTraversalDirection::Reverse
            }
            RelationalAuthorizationTraversalDirection::Reverse => {
                RelationalAuthorizationTraversalDirection::Forward
            }
        };
        Self::new(self.relation_kind, self.from_kind, self.to_kind, direction)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RelationalAuthorizationPathPlan {
    traversals: Vec<RelationalAuthorizationTraversal>,
    predicates: Vec<RelationalAuthorizationPredicate>,
    field_constraints: Vec<RelationalAuthorizationFieldConstraint>,
    entity_anchors: Vec<RelationalAuthorizationEntityAnchor>,
    resource_path: Option<(usize, EntityId)>,
    complete_transitive_required: bool,
    related_entities: Vec<RelationalAuthorizationRelatedEntityConstraint>,
    exact_adjacencies: Vec<RelationalAuthorizationExactAdjacencyConstraint>,
    materialization: Option<DerivedIndexId>,
}

impl RelationalAuthorizationPathPlan {
    pub fn new(
        traversals: impl IntoIterator<Item = RelationalAuthorizationTraversal>,
        predicates: impl IntoIterator<Item = RelationalAuthorizationPredicate>,
    ) -> Self {
        Self {
            traversals: traversals.into_iter().collect(),
            predicates: predicates.into_iter().collect(),
            field_constraints: Vec::new(),
            entity_anchors: Vec::new(),
            resource_path: None,
            complete_transitive_required: false,
            related_entities: Vec::new(),
            exact_adjacencies: Vec::new(),
            materialization: None,
        }
    }

    /// Answer this whole path from a maintained materialization of it: a
    /// point check is one stored pair, a listing one ordered range. Plan
    /// validation refuses it on a path that is not a plain chain.
    pub fn reading_materialization(mut self, index: DerivedIndexId) -> Self {
        self.materialization = Some(index);
        self
    }

    pub const fn materialization(&self) -> Option<DerivedIndexId> {
        self.materialization
    }

    /// Treat a transitive depth limit as an execution ceiling. A prohibition
    /// must reach a fixed point or refuse the observation.
    pub fn requiring_complete_transitive(mut self) -> Self {
        self.complete_transitive_required = true;
        self
    }

    pub(crate) const fn complete_transitive_required(&self) -> bool {
        self.complete_transitive_required
    }

    pub fn with_field_constraints(
        mut self,
        constraints: impl IntoIterator<Item = RelationalAuthorizationFieldConstraint>,
    ) -> Self {
        self.field_constraints = constraints.into_iter().collect();
        self
    }

    pub fn with_predicates(
        mut self,
        predicates: impl IntoIterator<Item = RelationalAuthorizationPredicate>,
    ) -> Self {
        self.predicates = predicates.into_iter().collect();
        self
    }

    pub fn with_entity_anchors(
        mut self,
        anchors: impl IntoIterator<Item = RelationalAuthorizationEntityAnchor>,
    ) -> Self {
        self.entity_anchors = anchors.into_iter().collect();
        self
    }

    /// Constrain the final `hops` to paths ending at this exact resource.
    /// The evaluator reads that segment from the resource toward the root.
    pub fn pin_resource_path(mut self, hops: usize, resource: EntityId) -> Self {
        if hops != 0 {
            let start = self.traversals.len().saturating_sub(hops);
            self.resource_path = Some((start, resource));
        }
        self
    }

    pub(crate) fn resource_path(&self) -> Option<(usize, EntityId)> {
        self.resource_path
    }

    pub fn with_related_entities(
        mut self,
        constraints: impl IntoIterator<Item = RelationalAuthorizationRelatedEntityConstraint>,
    ) -> Self {
        self.related_entities = constraints.into_iter().collect();
        self
    }

    pub fn with_exact_adjacencies(
        mut self,
        constraints: impl IntoIterator<Item = RelationalAuthorizationExactAdjacencyConstraint>,
    ) -> Self {
        self.exact_adjacencies = constraints.into_iter().collect();
        self
    }

    pub fn traversals(&self) -> &[RelationalAuthorizationTraversal] {
        &self.traversals
    }

    /// The compiled plan: per step, a closure lookup or a live read and its end.
    pub fn step_plans(&self) -> impl Iterator<Item = RelationalAuthorizationStepPlan> + '_ {
        self.traversals.iter().map(RelationalAuthorizationTraversal::step_plan)
    }

    pub fn predicates(&self) -> &[RelationalAuthorizationPredicate] {
        &self.predicates
    }

    pub fn field_constraints(&self) -> &[RelationalAuthorizationFieldConstraint] {
        &self.field_constraints
    }

    pub fn entity_anchors(&self) -> &[RelationalAuthorizationEntityAnchor] {
        &self.entity_anchors
    }

    pub fn related_entities(&self) -> &[RelationalAuthorizationRelatedEntityConstraint] {
        &self.related_entities
    }

    pub fn exact_adjacencies(&self) -> &[RelationalAuthorizationExactAdjacencyConstraint] {
        &self.exact_adjacencies
    }
}

#[derive(Debug)]
pub struct RelationalAuthorizationObservationPlan {
    snapshot: SnapshotHandle,
    principal: EntityId,
    scope: EntityId,
    principal_kind: KindId,
    scope_kind: KindId,
    paths: Vec<RelationalAuthorizationPathPlan>,
}

impl RelationalAuthorizationObservationPlan {
    pub fn try_new(
        snapshot: SnapshotHandle,
        principal: EntityId,
        scope: EntityId,
        principal_kind: KindId,
        scope_kind: KindId,
        paths: impl IntoIterator<Item = RelationalAuthorizationPathPlan>,
    ) -> Result<Self, RelationalAuthorizationPlanDenial> {
        Self::try_new_owned(
            snapshot,
            principal,
            scope,
            principal_kind,
            scope_kind,
            paths.into_iter().collect(),
        )
    }

    /// Consume caller-admitted owned path buffers without another collection.
    pub fn try_new_owned(
        snapshot: SnapshotHandle,
        principal: EntityId,
        scope: EntityId,
        principal_kind: KindId,
        scope_kind: KindId,
        paths: Vec<RelationalAuthorizationPathPlan>,
    ) -> Result<Self, RelationalAuthorizationPlanDenial> {
        let plan = Self {
            snapshot,
            principal,
            scope,
            principal_kind,
            scope_kind,
            paths,
        };
        validate_plan(&plan)?;
        Ok(plan)
    }

    pub fn snapshot(&self) -> &SnapshotHandle {
        &self.snapshot
    }

    pub const fn principal(&self) -> EntityId {
        self.principal
    }

    pub const fn scope(&self) -> EntityId {
        self.scope
    }

    pub const fn principal_kind(&self) -> KindId {
        self.principal_kind
    }

    pub const fn scope_kind(&self) -> KindId {
        self.scope_kind
    }

    pub fn paths(&self) -> &[RelationalAuthorizationPathPlan] {
        &self.paths
    }
}
