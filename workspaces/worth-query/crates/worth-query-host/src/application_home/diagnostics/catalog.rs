//! Descriptive value types of a Home's installed schema. They carry names,
//! declared laws and policies only: no runtime, handle or record value.

use worth_query_execution::facade::branch_merge::{ConcurrentRule, CustomPolicyLaws};

/// The installed schema, its merge policies and authorization topology, each
/// list sorted by name.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SchemaCatalog {
    pub schema_owner: String,
    pub schema_name: String,
    pub major: u32,
    pub minor: u32,
    pub entities: Vec<EntityDescriptor>,
    pub relations: Vec<RelationDescriptor>,
    pub invariants: Vec<InvariantDescriptor>,
    pub managed_indexes: Vec<IndexDescriptor>,
    pub operations: Vec<OperationContractSummary>,
    pub authorization: AuthorizationCatalog,
    pub name_schemes: Vec<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EntityDescriptor {
    pub name: String,
    pub aspects: Vec<AspectDescriptor>,
    pub fields: Vec<FieldDescriptor>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AspectDescriptor {
    /// The aspect's declared name.
    pub aspect_id: String,
    /// The aspect's stable numeric identity.
    pub identity: u64,
    pub absence_law: String,
    pub revision: u64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FieldDescriptor {
    pub aspect: String,
    pub name: String,
    pub value_type: String,
    pub scalar_family: String,
    pub unique: bool,
    pub equality_queryable: bool,
    pub writable: bool,
    pub merge_policy: FieldMergePolicySummary,
}

/// How a column merges where both sides changed it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FieldMergePolicySummary {
    FailOnConflict,
    MonotonicCounter,
    Custom {
        name: &'static str,
        version: u32,
        laws: CustomPolicyLaws,
    },
}

/// How a relation's targets under each source merge.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RelationMergePolicySummary {
    FailOnConflict,
    UnionOnly,
    TombstonedDelta { concurrent_rule: ConcurrentRule },
}

/// What deleting an endpoint of a relation does, one variant per declared policy.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RelationDeletionPolicySummary {
    RetainDanglingForAudit,
    CascadeDeleteRelations,
    RejectDeleteWithLiveRelations,
    RequireRelationDeletionInSameCommit,
    RequireRelationRetirement,
    CascadeDeleteEntities,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RelationDescriptor {
    pub name: String,
    pub from_entity: String,
    pub to_entity: String,
    pub deletion: RelationDeletionPolicySummary,
    pub graph_laws: Vec<GraphLawSummary>,
    pub payload_fields: Vec<FieldDescriptor>,
    pub merge_policy: RelationMergePolicySummary,
}

/// Which pairs a uniqueness law makes one edge.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EdgeUniquenessSummary {
    DirectedSemanticEdge,
    NormalizedSymmetricEdge,
}

/// How endpoints in different contexts may be related, where not forbidden.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CrossContextSummary {
    AllowExplicit,
    SchemaControlled,
}

/// One declared relation integrity law. Laws a relation does not declare are
/// not listed.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum GraphLawSummary {
    Acyclic,
    NoSelfEdges,
    Unique(EdgeUniquenessSummary),
    OwnedParentChild {
        child: String,
        aspect: String,
        field: String,
        cascade_delete: bool,
    },
    Cardinality {
        source_min: Option<u64>,
        source_max: Option<u64>,
        target_min: Option<u64>,
        target_max: Option<u64>,
        pair_min: Option<u64>,
        pair_max: Option<u64>,
    },
    Symmetric,
    SamePartition,
    CrossContext(CrossContextSummary),
    Orbit,
    MinReachability {
        minimum_reachable_targets: u32,
        target_kinds: Vec<String>,
    },
    /// A maintained reachability closure and its declared ceiling.
    ReachabilityClosure {
        index: String,
        max_depth: u32,
        max_pairs: u64,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InvariantDescriptor {
    pub name: String,
    pub major: u16,
    pub minor: u16,
    pub execution_point: String,
    pub enforcement: String,
    pub provider: String,
    pub cost_posture: String,
}

/// A managed index exactly as its installed definition declares it; the
/// strings are the definition's canonical tokens.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct IndexDescriptor {
    pub name: String,
    pub entity: String,
    pub provider: String,
    pub provider_version: u32,
    pub semantic_version: u16,
    pub structure: String,
    pub membership: String,
    pub probe_type: String,
    pub probe_scalar_family: String,
    pub maintenance: String,
    pub has_refinement: bool,
}

/// An operation's declared footprint. Fields are `owner.aspect.field`.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct OperationContractSummary {
    pub identity: String,
    pub read_entities: Vec<String>,
    pub read_fields: Vec<String>,
    pub read_relations: Vec<String>,
    pub write_fields: Vec<String>,
    pub creates_entities: Vec<String>,
    pub deletes_entities: Vec<String>,
    pub links_relations: Vec<String>,
    pub unlinks_relations: Vec<String>,
    pub emits_effects: Vec<String>,
    /// `(ability, scope_entity)`.
    pub required_abilities: Vec<(String, String)>,
    pub principal_only: bool,
    pub external_effect_family: Option<String>,
    pub has_aftermath: bool,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct AuthorizationCatalog {
    pub policies: Vec<String>,
    /// `(ability, scope_entity)`.
    pub abilities: Vec<(String, String)>,
    pub ability_policies: Vec<AbilityPolicyDescriptor>,
    pub principal_bindings: Vec<PrincipalBindingDescriptor>,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct AbilityPolicyDescriptor {
    pub ability: String,
    pub scope_entity: String,
    pub policy: String,
    pub path_count: usize,
    /// The compiled plan of each path, one entry per step
    /// (`closure:<index>`, `live:forward`, `live:backward` or `live:probe`).
    pub step_plans: Vec<Vec<String>>,
    /// The declared materialization index when the ability is opted in to
    /// full materialization: its single path then reads one stored pair per
    /// check (and walks the steps above while the materialization is over
    /// budget).
    pub materialization: Option<String>,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct PrincipalBindingDescriptor {
    pub binding: String,
    pub mapping_entity: String,
    pub principal_entity: String,
    pub target_relation: String,
}
