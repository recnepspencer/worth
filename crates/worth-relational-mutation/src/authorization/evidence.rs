use worth_foundational::facade::AspectFieldLocator;

use super::reachability_index::RelationalAuthorizationReachabilityDependency;
use crate::contracts::identity::data::primitives::KindId;
use crate::contracts::identity::data::record_ids::{EntityId, RelationId};
use worth_relational_branch::internal_port::snapshots::data::SnapshotHandle;

use super::{RelationalAuthorizationObservationPlan, RelationalAuthorizationTraversalDirection};

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct RelationalAuthorizationObservationIdentity(pub(crate) [u8; 32]);

impl RelationalAuthorizationObservationIdentity {
    pub(crate) const fn mint(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    pub const fn bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RelationalAuthorizationObservationFreshness {
    ExecutionStopped(crate::contracts::execution::denial_cause::RelationalExecutionDenialCause),
    Fresh,
    Stale,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct RelationalAuthorizationObservationCounters {
    pub paths_evaluated: usize,
    pub adjacency_lists_read: usize,
    pub adjacency_edges_inspected: usize,
    /// List lengths read to choose a side, without visiting the lists.
    pub adjacency_lengths_read: usize,
    pub relation_records_inspected: usize,
    pub entity_records_inspected: usize,
    pub predicate_fields_inspected: usize,
    pub relation_join_index_lookups: usize,
    pub relation_join_candidates_inspected: usize,
    /// Closure ranges read whole, one per (root, side).
    pub reachability_ranges_read: usize,
    /// Closure entries those ranges held.
    pub reachability_entries_read: usize,
    /// Single closure pairs looked up.
    pub reachability_pairs_probed: usize,
    /// Steps naming a closure that was over budget at the read, walked live
    /// instead (the closure's declared capacity is too small for its graph).
    pub reachability_fallbacks: usize,
    pub maximum_frontier_width: usize,
}

#[derive(Debug)]
pub struct RelationalAuthorizationPathObservation {
    observation: Option<RelationalAuthorizationObservationIdentity>,
    matched: bool,
    witness: Option<RelationalAuthorizationPathWitness>,
    dependencies: RelationalAuthorizationPathDependencies,
    exhaustive: bool,
}

// Path equality compares the observed meaning across equivalent reads.
// The issuing observation is checked independently by a crossing.
impl PartialEq for RelationalAuthorizationPathObservation {
    fn eq(&self, other: &Self) -> bool {
        self.has_same_decision_and_witness(other)
            && self.dependencies == other.dependencies
            && self.exhaustive == other.exhaustive
    }
}

impl Eq for RelationalAuthorizationPathObservation {}

/// One complete branch that independently satisfied an authorization path.
///
/// Ordinals preserve the installed traversal order, allowing a consumer to
/// retain an exact graph fact without reconstructing it from flattened
/// dependency sets.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RelationalAuthorizationPathWitness {
    entities: Vec<EntityId>,
}

impl RelationalAuthorizationPathWitness {
    pub(crate) const fn new(entities: Vec<EntityId>) -> Self {
        Self { entities }
    }

    pub fn entities(&self) -> &[EntityId] {
        &self.entities
    }

    pub fn entity_at(&self, traversal_ordinal: usize) -> Option<EntityId> {
        self.entities.get(traversal_ordinal).copied()
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct RelationalAuthorizationAdjacencyDependency {
    entity: EntityId,
    relation_kind: KindId,
    direction: RelationalAuthorizationTraversalDirection,
}

impl RelationalAuthorizationAdjacencyDependency {
    pub(crate) const fn new(
        entity: EntityId,
        relation_kind: KindId,
        direction: RelationalAuthorizationTraversalDirection,
    ) -> Self {
        Self {
            entity,
            relation_kind,
            direction,
        }
    }

    pub const fn entity(&self) -> EntityId {
        self.entity
    }

    pub const fn relation_kind(&self) -> KindId {
        self.relation_kind
    }

    pub const fn direction(&self) -> RelationalAuthorizationTraversalDirection {
        self.direction
    }
}

#[derive(Debug, Eq, PartialEq)]
pub struct RelationalAuthorizationPathDependencies {
    pub entities: Vec<EntityId>,
    pub relations: Vec<RelationId>,
    pub adjacency_lists: Vec<RelationalAuthorizationAdjacencyDependency>,
    pub fields: Vec<(EntityId, AspectFieldLocator)>,
    pub reachability: Vec<RelationalAuthorizationReachabilityDependency>,
}

impl RelationalAuthorizationPathObservation {
    pub(crate) fn new(
        matched: bool,
        witness: Option<RelationalAuthorizationPathWitness>,
        dependencies: RelationalAuthorizationPathDependencies,
        exhaustive: bool,
    ) -> Self {
        Self {
            observation: None,
            matched,
            witness,
            dependencies,
            exhaustive,
        }
    }

    pub const fn observation_identity(&self) -> Option<RelationalAuthorizationObservationIdentity> {
        self.observation
    }

    pub const fn matched(&self) -> bool {
        self.matched
    }

    pub const fn witness(&self) -> Option<&RelationalAuthorizationPathWitness> {
        self.witness.as_ref()
    }

    pub fn entities(&self) -> &[EntityId] {
        &self.dependencies.entities
    }

    pub fn relations(&self) -> &[RelationId] {
        &self.dependencies.relations
    }

    pub fn adjacency_lists(&self) -> &[RelationalAuthorizationAdjacencyDependency] {
        &self.dependencies.adjacency_lists
    }

    pub fn fields(&self) -> &[(EntityId, AspectFieldLocator)] {
        &self.dependencies.fields
    }

    pub fn reachability_reads(&self) -> &[RelationalAuthorizationReachabilityDependency] {
        &self.dependencies.reachability
    }

    pub const fn exhaustive(&self) -> bool {
        self.exhaustive
    }

    pub(crate) fn has_same_decision_and_witness(&self, other: &Self) -> bool {
        self.matched == other.matched && self.witness == other.witness
    }
}

/// Everything one authorization comparison reads besides its evidence: the
/// exact snapshot (whose contents never change), the comparing runtime
/// instance (the foreign-runtime check) and its installed schema authority
/// (the aspect plans field predicates read). Two comparisons under equal
/// bases reach the same verdict.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FreshnessBasis {
    pub snapshot: SnapshotHandle,
    pub runtime_instance_id: u64,
    pub schema_authority_digest: [u8; 32],
}

/// Relational-owned evidence minted from one actual immutable snapshot read.
///
/// Private fields and the absence of `Clone`/deserialization prevent callers
/// from restamping descriptive touched identifiers into observation authority.
#[derive(Debug)]
pub struct RelationalAuthorizationObservationEvidence {
    plan: RelationalAuthorizationObservationPlan,
    observation_identity: RelationalAuthorizationObservationIdentity,
    paths: Vec<RelationalAuthorizationPathObservation>,
    counters: RelationalAuthorizationObservationCounters,
    /// The last freshness verdict and the basis it compared under.
    freshness:
        std::sync::Mutex<Option<(FreshnessBasis, RelationalAuthorizationObservationFreshness)>>,
}

impl RelationalAuthorizationObservationEvidence {
    pub(crate) fn mint(
        plan: RelationalAuthorizationObservationPlan,
        observation_identity: RelationalAuthorizationObservationIdentity,
        mut paths: Vec<RelationalAuthorizationPathObservation>,
        counters: RelationalAuthorizationObservationCounters,
    ) -> Self {
        for path in &mut paths {
            path.observation = Some(observation_identity);
        }
        Self {
            plan,
            observation_identity,
            paths,
            counters,
            freshness: std::sync::Mutex::new(None),
        }
    }

    /// The verdict a previous comparison reached under an equal `basis`.
    pub fn freshness_at(
        &self,
        basis: &FreshnessBasis,
    ) -> Option<RelationalAuthorizationObservationFreshness> {
        let memo = self
            .freshness
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        memo.as_ref()
            .filter(|(compared, _)| compared == basis)
            .map(|(_, freshness)| *freshness)
    }

    /// Remember a completed comparison. Execution stops are never retained:
    /// they describe the request, not the basis.
    pub fn remember_freshness(
        &self,
        basis: FreshnessBasis,
        freshness: RelationalAuthorizationObservationFreshness,
    ) {
        if matches!(
            freshness,
            RelationalAuthorizationObservationFreshness::Fresh
                | RelationalAuthorizationObservationFreshness::Stale
        ) {
            *self
                .freshness
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = Some((basis, freshness));
        }
    }

    pub fn snapshot(&self) -> &SnapshotHandle {
        self.plan.snapshot()
    }

    pub const fn observation_identity(&self) -> RelationalAuthorizationObservationIdentity {
        self.observation_identity
    }

    pub const fn principal(&self) -> EntityId {
        self.plan.principal()
    }

    pub const fn scope(&self) -> EntityId {
        self.plan.scope()
    }

    pub fn paths(&self) -> &[RelationalAuthorizationPathObservation] {
        &self.paths
    }

    pub const fn counters(&self) -> RelationalAuthorizationObservationCounters {
        self.counters
    }

    pub(crate) fn comparison_plan_admitted<Stop>(
        &self,
        snapshot: &SnapshotHandle,
        admit: impl FnMut(u64, u64) -> Result<(), Stop>,
    ) -> Result<
        RelationalAuthorizationObservationPlan,
        super::RelationalAuthorizationPlanAdmissionStop<Stop>,
    > {
        self.plan.comparison_at_admitted(snapshot, admit)
    }
}

#[doc(hidden)]
pub trait RelationalAuthorizationObservationEvidenceOwnerPort: Sized {
    fn mint(
        plan: RelationalAuthorizationObservationPlan,
        observation_identity: RelationalAuthorizationObservationIdentity,
        paths: Vec<RelationalAuthorizationPathObservation>,
        counters: RelationalAuthorizationObservationCounters,
    ) -> Self;

    fn comparison_plan_admitted<Stop>(
        &self,
        snapshot: &SnapshotHandle,
        admit: impl FnMut(u64, u64) -> Result<(), Stop>,
    ) -> Result<
        RelationalAuthorizationObservationPlan,
        super::RelationalAuthorizationPlanAdmissionStop<Stop>,
    >;
}

impl RelationalAuthorizationObservationEvidenceOwnerPort
    for RelationalAuthorizationObservationEvidence
{
    fn mint(
        plan: RelationalAuthorizationObservationPlan,
        observation_identity: RelationalAuthorizationObservationIdentity,
        paths: Vec<RelationalAuthorizationPathObservation>,
        counters: RelationalAuthorizationObservationCounters,
    ) -> Self {
        Self::mint(plan, observation_identity, paths, counters)
    }

    fn comparison_plan_admitted<Stop>(
        &self,
        snapshot: &SnapshotHandle,
        admit: impl FnMut(u64, u64) -> Result<(), Stop>,
    ) -> Result<
        RelationalAuthorizationObservationPlan,
        super::RelationalAuthorizationPlanAdmissionStop<Stop>,
    > {
        self.comparison_plan_admitted(snapshot, admit)
    }
}

#[doc(hidden)]
pub trait RelationalAuthorizationPathWitnessOwnerPort: Sized {
    fn new(entities: Vec<EntityId>) -> Self;
}

impl RelationalAuthorizationPathWitnessOwnerPort for RelationalAuthorizationPathWitness {
    fn new(entities: Vec<EntityId>) -> Self {
        Self::new(entities)
    }
}

#[doc(hidden)]
pub trait RelationalAuthorizationPathObservationOwnerPort: Sized {
    fn new(
        matched: bool,
        witness: Option<RelationalAuthorizationPathWitness>,
        dependencies: RelationalAuthorizationPathDependencies,
        exhaustive: bool,
    ) -> Self;

    fn has_same_decision_and_witness(&self, other: &Self) -> bool;
}

impl RelationalAuthorizationPathObservationOwnerPort for RelationalAuthorizationPathObservation {
    fn new(
        matched: bool,
        witness: Option<RelationalAuthorizationPathWitness>,
        dependencies: RelationalAuthorizationPathDependencies,
        exhaustive: bool,
    ) -> Self {
        Self::new(matched, witness, dependencies, exhaustive)
    }

    fn has_same_decision_and_witness(&self, other: &Self) -> bool {
        self.has_same_decision_and_witness(other)
    }
}
