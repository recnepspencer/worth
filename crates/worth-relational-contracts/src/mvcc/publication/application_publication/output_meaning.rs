//! Descriptive role and producer meaning carried by canonical output.
use crate::identity::data::{EntityId, KindId};
use crate::transactions::data::primitives::EntityReference;

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RequiredOutputPublicationMeaning {
    pub implementation: super::producing_implementation::RequiredOutputProducingImplementation,
    pub family: String,
    pub source_scope: EntityId,
    pub source_partition: worth_foundational_identities::facade::CanonicalDigestId,
    pub source_epoch: worth_foundational_identities::facade::CanonicalDigestId,
}

impl RequiredOutputPublicationMeaning {
    // A new build succeeds the same authored route. Exact readmission still
    // compares the complete original meaning, including its implementation.
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum RequiredOutputRolePosture {
    Create,
    Preserve,
    Retire,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RequiredOutputRoleTarget {
    pub role: String,
    pub entity_name: String,
    pub kind: KindId,
    pub posture: RequiredOutputRolePosture,
    pub target: EntityReference,
}

/// Operations used by the Relational owners.
pub trait RequiredOutputPublicationMeaningOwnerPort: Sized {
    fn same_route(&self, other: &Self) -> bool;
}

impl RequiredOutputPublicationMeaningOwnerPort for RequiredOutputPublicationMeaning {
    fn same_route(&self, other: &Self) -> bool {
        self.family == other.family
            && self.source_scope == other.source_scope
            && self.source_partition == other.source_partition
    }
}
