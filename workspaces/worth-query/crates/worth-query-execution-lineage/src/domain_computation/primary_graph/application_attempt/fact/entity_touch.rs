use worth_relational::facade::identity::EntityId;

use super::WorthQueryApplicationObservedFact;

pub fn evaluate(fact: &WorthQueryApplicationObservedFact, candidate: EntityId) -> bool {
    match fact {
        WorthQueryApplicationObservedFact::RelationFieldRevision(observed) => {
            observed.edge.from == candidate || observed.edge.to == candidate
        }
        // Complete Source currentness is compared at its owning Native record;
        // no narrower row membership is claimed by this locator.
        WorthQueryApplicationObservedFact::ManagedIndexSource { .. }
        // Authorization support does not declare an operation entity read target.
        | WorthQueryApplicationObservedFact::SourceReadAuthorization { .. } => false,
        WorthQueryApplicationObservedFact::ComponentSelection { observation } => {
            observation.touches_entity(candidate)
        }
        WorthQueryApplicationObservedFact::Aggregate { observation } => {
            observation.native().contains(candidate)
        }
        WorthQueryApplicationObservedFact::DerivedSource { observation } => observation.native().data().entity_dependencies()
            .binary_search_by_key(&candidate, |(entity,_)| *entity).is_ok(),
        WorthQueryApplicationObservedFact::IndexedRelationSelection { observation } => {
            observation.anchors().contains(&candidate)
                || observation.matches().iter().any(|found| {
                    found.relation.source == candidate || found.relation.target == candidate
                })
        }
        WorthQueryApplicationObservedFact::OwnedChild { observation } => {
            observation.point().owner == candidate || observation.child() == Some(candidate)
        }
        WorthQueryApplicationObservedFact::StructuralWalk { observation } => observation
            .native()
            .visits()
            .iter()
            .any(|v| v.entity.entity_id == candidate),
        WorthQueryApplicationObservedFact::SourcePublication { observation } => {
            observation.touches_entity(candidate)
        }
        WorthQueryApplicationObservedFact::CurrentOutput { observation } => {
            observation.producer() == candidate || observation.answer.entities().contains(&candidate)
        }
        WorthQueryApplicationObservedFact::RetiredOutputEntity { entity_id, .. } => {
            *entity_id == candidate
        }
        WorthQueryApplicationObservedFact::SourceEntity { entity_id } => *entity_id == candidate,
        WorthQueryApplicationObservedFact::SourceAspectRevision { entity_id, .. } => {
            *entity_id == candidate
        }
        WorthQueryApplicationObservedFact::SourceFieldRevision { entity_id, .. } => {
            *entity_id == candidate
        }
        WorthQueryApplicationObservedFact::SourceAdjacencyRevision {
            anchor, endpoints, ..
        } => *anchor == candidate || endpoints.contains(&candidate),
        WorthQueryApplicationObservedFact::Entity { entity_id, .. }
        | WorthQueryApplicationObservedFact::AspectPresence { entity_id, .. }
        | WorthQueryApplicationObservedFact::Field { entity_id, .. }
        | WorthQueryApplicationObservedFact::AbsentField { entity_id, .. }
        | WorthQueryApplicationObservedFact::OptionalAspectAbsent { entity_id, .. } => {
            *entity_id == candidate
        }
        // A group read rests on group state, which no entity record carries.
        // A name-history read rests on lineage the index records, whose
        // live records the decision keys as entity facts of their own.
        WorthQueryApplicationObservedFact::PersistentGroup { .. }
        | WorthQueryApplicationObservedFact::PersistentNameHistory { .. } => false,
        WorthQueryApplicationObservedFact::Relation { from, to, .. } => {
            *from == candidate || *to == candidate
        }
        WorthQueryApplicationObservedFact::Adjacency {
            anchor, relations, ..
        } => {
            *anchor == candidate
                || relations
                    .iter()
                    .any(|relation| relation.from == candidate || relation.to == candidate)
        }
        WorthQueryApplicationObservedFact::IndexedEntitySelection { candidates, .. } => {
            candidates.contains(&candidate)
        }
        WorthQueryApplicationObservedFact::WorkflowDefinitionPredecessor {
            lineage,
            expected_definition,
            ..
        } => {
            lineage.is_some_and(|entity| entity == candidate)
                || expected_definition.is_some_and(|entity| entity == candidate)
        }
        WorthQueryApplicationObservedFact::WorkflowDefinitionCurrent {
            lineage,
            expected_definition,
            ..
        } => *lineage == candidate || *expected_definition == candidate,
        WorthQueryApplicationObservedFact::WorkflowInstanceCapacity {
            lineage, instances, ..
        } => {
            *lineage == candidate
                || instances
                    .iter()
                    .any(|relation| relation.from == candidate || relation.to == candidate)
        }
        WorthQueryApplicationObservedFact::WorkflowHistoryBasis { .. } => false,
    }
}
