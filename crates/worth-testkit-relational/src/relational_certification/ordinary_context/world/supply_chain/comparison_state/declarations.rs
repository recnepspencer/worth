pub use {std::collections::BTreeMap, std::collections::BTreeSet};

pub use {crate::relational_certification::ordinary_context::world::supply_chain::schema::EntityRecord, crate::relational_certification::ordinary_context::world::supply_chain::schema::RelationEdge, crate::relational_certification::ordinary_context::world::supply_chain::schema::SchemaError, crate::relational_certification::ordinary_context::world::supply_chain::schema::SchemaVersion};
pub use {crate::relational_certification::ordinary_context::world::supply_chain::semantic_key::BranchLabel, crate::relational_certification::ordinary_context::world::supply_chain::semantic_key::EntityKey, crate::relational_certification::ordinary_context::world::supply_chain::semantic_key::RelationKey, crate::relational_certification::ordinary_context::world::supply_chain::semantic_key::SemanticPath};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ObservedSupplyChainState {
    pub schema: SchemaVersion,
    pub entities: BTreeMap<EntityKey, EntityRecord>,
    pub relations: BTreeMap<RelationKey, RelationEdge>,
    pub relation_vector: Vec<RelationEdge>,
    pub absent_entities: BTreeSet<EntityKey>,
    pub absent_relations: BTreeSet<RelationKey>,
    pub branch: BranchLabel,
    pub parent: Option<BranchLabel>,
    pub lineage: Vec<BranchLabel>,
    pub accepted: Vec<crate::relational_certification::ordinary_context::world::supply_chain::scenario_delta_vocabulary::DeltaId>,
    pub history: Vec<crate::relational_certification::ordinary_context::world::supply_chain::oracle::ancestry::AcceptedDelta>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ComparisonMismatch {
    MissingEntity(EntityKey),
    MissingRelation(RelationKey),
    EntityValue(SemanticPath),
    RelationTarget(RelationKey),
    RelationSource(RelationKey),
    EntityAbsence(EntityKey),
    RelationAbsence(RelationKey),
    SiblingFactLeak {
        expected: BranchLabel,
        observed: BranchLabel,
    },
    FloatingBranchSelection(BranchLabel),
    WrongAncestry {
        expected: BranchLabel,
        observed: Option<BranchLabel>,
    },
    AcceptedDeltaOrder {
        expected: Vec<crate::relational_certification::ordinary_context::world::supply_chain::scenario_delta_vocabulary::DeltaId>,
        observed: Vec<crate::relational_certification::ordinary_context::world::supply_chain::scenario_delta_vocabulary::DeltaId>,
    },
    AcceptedHistory {
        expected: Vec<crate::relational_certification::ordinary_context::world::supply_chain::oracle::ancestry::AcceptedDelta>,
        observed: Vec<crate::relational_certification::ordinary_context::world::supply_chain::oracle::ancestry::AcceptedDelta>,
    },
    DuplicateRelation(RelationKey),
    MissingRelationVector(RelationKey),
    UnexpectedRelationVector(RelationKey),
    RelationVectorValue(RelationKey),
    IllegalEndpoint(SchemaError),
    SchemaMeaning {
        expected: SchemaVersion,
        observed: SchemaVersion,
    },
    UnexpectedEntity(EntityKey),
    UnexpectedRelation(RelationKey),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ComparisonFailure {
    pub mismatch: ComparisonMismatch,
}
