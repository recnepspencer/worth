use super::{
    BridgeAuthorizationCorrespondenceIdentity, BridgeAuthorizationDependencyCardinality,
    BridgeAuthorizationRuleEffect,
};

use worth_foundational_identities::facade::CanonicalDigestId;
use worth_relational::facade::authorization::{
    RelationalAuthorizationObservationEvidence, RelationalAuthorizationObservationIdentity,
    RelationalAuthorizationPathObservation, RelationalAuthorizationRecordedActorObservation,
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BridgeAuthorizationBindingIdentity {
    runtime_ordinal: u64,
    generation: u64,
    package_identity: CanonicalDigestId,
    schema_identity: CanonicalDigestId,
}

impl BridgeAuthorizationBindingIdentity {
    pub const fn new(
        runtime_ordinal: u64,
        generation: u64,
        package_identity: CanonicalDigestId,
        schema_identity: CanonicalDigestId,
    ) -> Self {
        Self {
            runtime_ordinal,
            generation,
            package_identity,
            schema_identity,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BridgeAuthorizationClauseContract {
    identity: [u8; 32],
    kind: ClauseContractKind,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ClauseContractKind {
    RelationalPath { allow_guard: bool },
    RecordedActor(BridgeRecordedActorComparison),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ClauseObservationKind {
    RelationalPath { narrowed_by_guard: bool },
    RecordedActor(BridgeRecordedActorComparison),
}

impl BridgeAuthorizationClauseContract {
    pub const fn new(identity: [u8; 32]) -> Self {
        Self {
            identity,
            kind: ClauseContractKind::RelationalPath { allow_guard: false },
        }
    }

    pub const fn guarded(identity: [u8; 32]) -> Self {
        Self {
            identity,
            kind: ClauseContractKind::RelationalPath { allow_guard: true },
        }
    }

    pub const fn recorded_actor(
        identity: [u8; 32],
        comparison: BridgeRecordedActorComparison,
    ) -> Self {
        Self {
            identity,
            kind: ClauseContractKind::RecordedActor(comparison),
        }
    }

    pub const fn identity(&self) -> &[u8; 32] {
        &self.identity
    }

    pub(super) fn admits(&self, observation: &BridgeAuthorizationClauseObservation) -> bool {
        if self.identity() != observation.identity() {
            return false;
        }
        match (self.kind, observation.kind) {
            (
                ClauseContractKind::RelationalPath { allow_guard },
                ClauseObservationKind::RelationalPath { narrowed_by_guard },
            ) => allow_guard || !narrowed_by_guard,
            (
                ClauseContractKind::RecordedActor(expected),
                ClauseObservationKind::RecordedActor(observed),
            ) => expected == observed,
            _ => false,
        }
    }
}

pub type BridgeAuthorizationRequirementContract =
    BridgeAuthorizationRequirement<BridgeAuthorizationClauseContract>;
pub type BridgeAuthorizationRuleContract =
    BridgeAuthorizationRule<BridgeAuthorizationClauseContract>;
pub type BridgeAuthorizationRequirementObservation =
    BridgeAuthorizationRequirement<BridgeAuthorizationClauseObservation>;
pub type BridgeAuthorizationRuleObservation =
    BridgeAuthorizationRule<BridgeAuthorizationClauseObservation>;

/// Preserves the ordered Bridge clause metadata absent from Signal's shape.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BridgeAuthorizationRequirement<Clause> {
    pub(super) clauses: Vec<Clause>,
}

impl<Clause> BridgeAuthorizationRequirement<Clause> {
    pub fn any(clauses: impl IntoIterator<Item = Clause>) -> Self {
        Self {
            clauses: clauses.into_iter().collect(),
        }
    }

    pub fn clauses(&self) -> &[Clause] {
        &self.clauses
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BridgeAuthorizationRule<Clause> {
    pub(super) effect: BridgeAuthorizationRuleEffect,
    pub(super) requirements: Vec<BridgeAuthorizationRequirement<Clause>>,
}

impl<Clause> BridgeAuthorizationRule<Clause> {
    pub fn all(
        effect: BridgeAuthorizationRuleEffect,
        requirements: impl IntoIterator<Item = BridgeAuthorizationRequirement<Clause>>,
    ) -> Self {
        Self {
            effect,
            requirements: requirements.into_iter().collect(),
        }
    }

    pub const fn effect(&self) -> BridgeAuthorizationRuleEffect {
        self.effect
    }

    pub fn requirements(&self) -> &[BridgeAuthorizationRequirement<Clause>] {
        &self.requirements
    }
}

pub struct BridgeAuthorizationInstallationRequest {
    pub(super) correspondence: BridgeAuthorizationCorrespondenceIdentity,
    pub(super) binding_identity: BridgeAuthorizationBindingIdentity,
    pub(super) ability: String,
    pub(super) scope_entity: String,
    pub(super) policy: String,
    pub(super) rules: Vec<BridgeAuthorizationRuleContract>,
}

impl BridgeAuthorizationInstallationRequest {
    pub fn new(
        installed_policy_identity: &CanonicalDigestId,
        binding_identity: BridgeAuthorizationBindingIdentity,
        ability: impl Into<String>,
        scope_entity: impl Into<String>,
        policy: impl Into<String>,
        rules: impl IntoIterator<Item = BridgeAuthorizationRuleContract>,
    ) -> Self {
        Self {
            correspondence: BridgeAuthorizationCorrespondenceIdentity::new(
                *installed_policy_identity.bytes(),
            ),
            binding_identity,
            ability: ability.into(),
            scope_entity: scope_entity.into(),
            policy: policy.into(),
            rules: rules.into_iter().collect(),
        }
    }
}

/// Authorization input derived from a Relational observation.
///
/// ```compile_fail,E0624
/// use worth_runtime_bridge::facade::{
///     BridgeAuthorizationClauseObservation, BridgeAuthorizationDependencyCardinality,
/// };
/// let _ = BridgeAuthorizationClauseObservation::new(
///     [1; 32], true, true,
///     BridgeAuthorizationDependencyCardinality { entities: 0, relations: 0, adjacency_lists: 0, fields: 0 },
/// );
/// ```
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BridgeAuthorizationClauseObservation {
    identity: [u8; 32],
    source: Option<RelationalAuthorizationObservationIdentity>,
    kind: ClauseObservationKind,
    matched: bool,
    exhaustive: bool,
    dependencies: BridgeAuthorizationDependencyCardinality,
}

impl BridgeAuthorizationClauseObservation {
    pub(super) const fn new(
        identity: [u8; 32],
        matched: bool,
        exhaustive: bool,
        dependencies: BridgeAuthorizationDependencyCardinality,
    ) -> Self {
        Self {
            identity,
            source: None,
            kind: ClauseObservationKind::RelationalPath {
                narrowed_by_guard: false,
            },
            matched,
            exhaustive,
            dependencies,
        }
    }

    pub fn from_relational_path(
        identity: [u8; 32],
        path: &RelationalAuthorizationPathObservation,
    ) -> Self {
        Self::from_guarded_relational_path(identity, path, true)
    }

    /// A guard may narrow the underlying match.
    pub fn from_guarded_relational_path(
        identity: [u8; 32],
        path: &RelationalAuthorizationPathObservation,
        guard_admitted: bool,
    ) -> Self {
        let mut observation = Self::new(
            identity,
            path.matched() && guard_admitted,
            path.exhaustive(),
            BridgeAuthorizationDependencyCardinality {
                entities: path.entities().len(),
                relations: path.relations().len(),
                adjacency_lists: path.adjacency_lists().len(),
                fields: path.fields().len(),
            },
        );
        observation.source = path.observation_identity();
        observation.kind = ClauseObservationKind::RelationalPath {
            narrowed_by_guard: !guard_admitted,
        };
        observation
    }

    /// Evaluates a required recorded-actor clause using a live actor read
    /// from the exact snapshot and principal of the policy observation.
    pub fn from_recorded_actor(
        identity: [u8; 32],
        evidence: &RelationalAuthorizationObservationEvidence,
        recorded: Option<&RelationalAuthorizationRecordedActorObservation>,
        comparison: BridgeRecordedActorComparison,
    ) -> Self {
        let recorded = recorded.filter(|actor| actor.snapshot() == evidence.snapshot());
        let matched = recorded
            .and_then(|recorded| recorded.actor())
            .is_some_and(|actor| match comparison {
                BridgeRecordedActorComparison::SamePrincipal => actor == evidence.principal(),
                BridgeRecordedActorComparison::DifferentPrincipal => actor != evidence.principal(),
            });
        let mut observation = Self::new(
            identity,
            matched,
            true,
            BridgeAuthorizationDependencyCardinality {
                entities: usize::from(recorded.is_some()),
                relations: 0,
                adjacency_lists: 0,
                fields: if recorded.is_some() { 3 } else { 0 },
            },
        );
        observation.source = Some(evidence.observation_identity());
        observation.kind = ClauseObservationKind::RecordedActor(comparison);
        observation
    }

    pub(super) const fn identity(&self) -> &[u8; 32] {
        &self.identity
    }

    pub(super) const fn matched(&self) -> bool {
        self.matched
    }

    pub(super) const fn exhaustive(&self) -> bool {
        self.exhaustive
    }

    pub(super) const fn dependencies(&self) -> BridgeAuthorizationDependencyCardinality {
        self.dependencies
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BridgeRecordedActorComparison {
    SamePrincipal,
    DifferentPrincipal,
}

pub struct BridgeAuthorizationObservation {
    pub(super) correspondence: BridgeAuthorizationCorrespondenceIdentity,
    pub(super) dependency_identity: [u8; 32],
    pub(super) rules: Vec<BridgeAuthorizationRuleObservation>,
    pub(super) source_matches: bool,
}

impl BridgeAuthorizationObservation {
    pub fn new(
        correspondence: BridgeAuthorizationCorrespondenceIdentity,
        evidence: &RelationalAuthorizationObservationEvidence,
        rules: impl IntoIterator<Item = BridgeAuthorizationRuleObservation>,
    ) -> Self {
        let identity = evidence.observation_identity();
        let rules: Vec<_> = rules.into_iter().collect();
        let source_matches = rules
            .iter()
            .flat_map(|rule| &rule.requirements)
            .flat_map(|requirement| &requirement.clauses)
            .all(|clause| clause.source == Some(identity));
        Self {
            correspondence,
            dependency_identity: *identity.bytes(),
            rules,
            source_matches,
        }
    }
}
