mod deletion;
mod endpoints;
mod graph;
pub(crate) use graph::ApplicationRelationGraphLawRef;
pub use graph::ApplicationRelationGraphLaws;
mod law_meaning;
mod minimum;
mod ownership;
mod record;
mod recursion;
pub use recursion::{
    ApplicationRelationRecursion, ApplicationRelationRecursionRecord,
    UNINDEXED_TRANSITIVE_DEPTH_CEILING,
};
pub(crate) use law_meaning::{ApplicationRelationLawMeaning, ApplicationRelationLawValue};
pub use minimum::ApplicationRelationMinimumReachability;
pub use ownership::{
    ApplicationOwnedChildKey, ApplicationRelationOwnership, ApplicationRelationOwnershipDenial,
    ApplicationRelationOwnershipRecord,
};
pub use record::{
    ApplicationRelationIntegrityRecord, ApplicationRelationMinimumReachabilityRecord,
};
pub use worth_foundational::UniquenessScope as ApplicationRelationUniquenessScope;

pub use deletion::ApplicationRelationDeletionPolicy;
pub use endpoints::{ApplicationRelationCrossContextPolicy, ApplicationRelationEndpoints};

use super::{ApplicationSchemaDeclarationDenial, ApplicationSchemaMember};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct ApplicationRelationIntegrity {
    pub endpoints: ApplicationRelationEndpoints,
    pub cardinality: ApplicationRelationCardinality,
    pub deletion: ApplicationRelationDeletionPolicy,
    /// Every source-to-target path must be free of cycles at the commit boundary.
    pub acyclic: bool,
    /// Each surviving directed edge must have its reverse on this same relation.
    pub symmetric: bool,
    /// Every member has exactly one successor and predecessor of its own kind.
    pub orbit: bool,
    /// Physical edge multiplicity is bounded by the declared semantic scope.
    pub unique: Option<ApplicationRelationUniquenessScope>,
    /// Every surviving edge must connect entities in the same native partition.
    pub same_partition_endpoints: bool,
    /// Every source must reach this many distinct targets of the selected entity kinds.
    pub reaches_at_least: Option<ApplicationRelationMinimumReachability>,
    /// Sources are children keyed under their one target owner.
    pub owned: Option<ApplicationRelationOwnership>,
    /// A maintained reachability closure over this self relation.
    pub recursive: Option<ApplicationRelationRecursion>,
}

impl ApplicationRelationIntegrity {
    pub const fn new(
        endpoints: ApplicationRelationEndpoints,
        cardinality: ApplicationRelationCardinality,
        deletion: ApplicationRelationDeletionPolicy,
    ) -> Self {
        Self {
            endpoints,
            cardinality,
            deletion,
            acyclic: false,
            symmetric: false,
            orbit: false,
            unique: None,
            same_partition_endpoints: false,
            reaches_at_least: None,
            owned: None,
            recursive: None,
        }
    }

    pub const fn same_context_unbounded_retain_dangling() -> Self {
        Self::new(
            ApplicationRelationEndpoints::same_context(true),
            ApplicationRelationCardinality::unbounded(),
            ApplicationRelationDeletionPolicy::RetainDanglingForAudit,
        )
    }

    pub const fn same_context_no_self_edges_unbounded_retain_dangling() -> Self {
        Self::new(
            ApplicationRelationEndpoints::same_context(false),
            ApplicationRelationCardinality::unbounded(),
            ApplicationRelationDeletionPolicy::RetainDanglingForAudit,
        )
    }

    pub const fn cross_context_policy(self) -> ApplicationRelationCrossContextPolicy {
        self.endpoints.cross_context_policy
    }

    /// Refuse a proposed commit whose edges close a directed cycle.
    pub const fn acyclic(mut self) -> Self {
        self.acyclic = true;
        self
    }

    /// Require the reverse of every surviving source-to-target edge.
    pub const fn symmetric(mut self) -> Self {
        self.symmetric = true;
        self
    }

    /// Require a permutation of the relation's homogeneous entity kind.
    /// Existing endpoint, cardinality and deletion policies remain conjunctive.
    pub const fn orbit(mut self) -> Self {
        self.orbit = true;
        self
    }

    /// Require distinct reachable targets at the proposed publication boundary.
    /// Kind names can be obtained from typed entity references with `.name()`.
    pub const fn reaches_at_least(mut self, minimum: u32, kinds: &'static [&'static str]) -> Self {
        self.reaches_at_least = Some(ApplicationRelationMinimumReachability {
            minimum_reachable_targets: minimum,
            target_kinds: kinds,
        });
        self
    }

    /// Require both endpoints to belong to the same native partition.
    pub const fn same_partition_endpoints(mut self) -> Self {
        self.same_partition_endpoints = true;
        self
    }

    /// Refuse physical duplicate edges within this declared scope.
    pub const fn unique(mut self, scope: ApplicationRelationUniquenessScope) -> Self {
        self.unique = Some(scope);
        self
    }

    /// Maintain a reachability closure of this self relation, refusing any
    /// commit that would exceed `max_depth` or `max_pairs`.
    pub const fn recursive(mut self, index: &'static str, max_depth: u32, max_pairs: u64) -> Self {
        self.recursive = Some(ApplicationRelationRecursion {
            index,
            max_depth,
            max_pairs,
        });
        self
    }
}

pub(super) fn validate_relation_integrity(
    members: &[ApplicationSchemaMember],
) -> Result<(), ApplicationSchemaDeclarationDenial> {
    if members.iter().any(|member| {
        matches!(
            member,
            ApplicationSchemaMember::Relation { integrity, from, to, .. }
                if !integrity.graph_laws().is_valid(from, to)
                    || integrity.recursive.as_ref().is_some_and(|closure| !closure.is_valid(from, to))
        )
    }) || !recursion_names_are_unique(members) {
        Err(ApplicationSchemaDeclarationDenial::InvalidRelationIntegrity)
    } else {
        ownership::validate(members).map_err(|(relation, cause)| {
            ApplicationSchemaDeclarationDenial::InvalidRelationOwnership { relation, cause }
        })?;
        minimum::validate_minimum_kinds(members)
    }
}

/// Two closures may not share a name.
fn recursion_names_are_unique(members: &[ApplicationSchemaMember]) -> bool {
    let mut names = std::collections::BTreeSet::new();
    members.iter().all(|member| match member {
        ApplicationSchemaMember::Relation { integrity, .. } => integrity
            .recursive
            .as_ref()
            .is_none_or(|closure| names.insert(closure.index.as_str())),
        _ => true,
    })
}

pub use worth_foundational::RelationCardinality as ApplicationRelationCardinality;
