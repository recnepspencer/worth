//! What the sealed facts of a partitioned computation hold beyond their
//! inline values: every key's names and locator, every fact's owned values
//! and lists, and every reader list, as `ChargedBytes` declares them.

use worth_execution::ChargedBytes;
use worth_proof::CanonicalUniqueVec;

use super::super::super::fact::{WorthQueryApplicationFactKey, WorthQueryApplicationObservedFact};
use super::{ComputationFactReaders, SealedComputationFact};

fn bytes(count: usize) -> u64 {
    u64::try_from(count).unwrap_or(u64::MAX)
}

/// A list's allocation: its capacity of inline values. The listed values own
/// nothing more.
fn list<T>(values: &Vec<T>) -> u64 {
    bytes(values.capacity().saturating_mul(std::mem::size_of::<T>()))
}

/// A checked list's allocation: its capacity of inline keys.
fn canonical<T>(values: &CanonicalUniqueVec<T>) -> u64 {
    bytes(values.capacity().saturating_mul(std::mem::size_of::<T>()))
}

impl ChargedBytes for WorthQueryApplicationFactKey {
    fn additional_charged_bytes(&self) -> u64 {
        match self {
            // The native read retains its own actual backing and custody.
            Self::ComponentSelection(_)
            | Self::ManagedIndexSource(_)
            | Self::AppliedSource(_)
            | Self::SourceReadAuthorization(_)
            | Self::SourcePublication(_)
            | Self::StructuralWalk(_)
            | Self::Aggregate(_) => 0,
            Self::RelationField(read) => bytes(read.relation.capacity())
                .saturating_add(bytes(read.locator.owned_allocation_capacity_bytes())),
            Self::Entity { entity, .. } => bytes(entity.capacity()),
            Self::AspectPresence {
                entity, locator, ..
            }
            | Self::Field {
                entity, locator, ..
            } => bytes(entity.capacity())
                .saturating_add(bytes(locator.owned_allocation_capacity_bytes())),
            Self::Relation { relation, .. } | Self::Adjacency { relation, .. } => {
                bytes(relation.capacity())
            }
            Self::PersistentGroup(read) => {
                bytes(read.group_kind.capacity()).saturating_add(bytes(read.member_kind.capacity()))
            }
            Self::PersistentNameHistory(read) => read.charged_bytes(),
        }
    }
}

impl ChargedBytes for WorthQueryApplicationObservedFact {
    fn additional_charged_bytes(&self) -> u64 {
        match self {
            Self::RelationFieldRevision(observed) => bytes(observed.locator.owned_allocation_capacity_bytes()),
            Self::RetiredOutputEntity { read_locator, .. } => bytes(read_locator.capacity()),
            Self::SourceAspectRevision { aspect, .. } | Self::AspectPresence { aspect, .. } => {
                bytes(aspect.owned_allocation_capacity_bytes())
            }
            Self::SourceFieldRevision { locator, .. }
            | Self::AbsentField { locator, .. }
            | Self::OptionalAspectAbsent { locator, .. } => {
                bytes(locator.owned_allocation_capacity_bytes())
            }
            Self::SourceAdjacencyRevision { endpoints, .. } => endpoints.additional_charged_bytes(),
            Self::Field { locator, value, .. } => bytes(locator.owned_allocation_capacity_bytes())
                .saturating_add(bytes(value.owned_allocation_capacity_bytes())),
            Self::Relation {
                matching_relations, ..
            } => list(matching_relations),
            Self::Adjacency { relations, .. } => list(relations),
            Self::PersistentGroup { read, answer } => {
                bytes(read.group_kind.capacity()).saturating_add(answer.charged_bytes())
            }
            Self::PersistentNameHistory { read, answer } => {
                read.charged_bytes().saturating_add(answer.charged_bytes())
            }
            // The index definition is shared with the index, not owned here.
            Self::IndexedEntitySelection {
                locator,
                value,
                candidates,
                ..
            } => bytes(locator.owned_allocation_capacity_bytes())
                .saturating_add(bytes(value.owned_allocation_capacity_bytes()))
                .saturating_add(list(candidates)),
            Self::OwnedChild { observation } => observation.charged_bytes(),
            Self::WorkflowInstanceCapacity { instances, .. } => list(instances),
            Self::ComponentSelection { .. }
            | Self::ManagedIndexSource { .. }
            | Self::SourceReadAuthorization { .. }
            | Self::SourcePublication { .. }
            | Self::DerivedSource { .. }
            | Self::StructuralWalk { .. }
            | Self::IndexedRelationSelection { .. }
            | Self::Aggregate { .. }
            | Self::SourceEntity { .. }
            | Self::Entity { .. }
            | Self::WorkflowDefinitionPredecessor { .. }
            | Self::WorkflowDefinitionCurrent { .. }
            | Self::WorkflowHistoryBasis { .. } => 0,
        }
    }
}

impl ChargedBytes for ComputationFactReaders {
    fn additional_charged_bytes(&self) -> u64 {
        canonical(&self.item_keys).saturating_add(canonical(&self.partitions))
    }
}

impl ChargedBytes for SealedComputationFact {
    fn additional_charged_bytes(&self) -> u64 {
        self.readers.additional_charged_bytes()
    }
}
