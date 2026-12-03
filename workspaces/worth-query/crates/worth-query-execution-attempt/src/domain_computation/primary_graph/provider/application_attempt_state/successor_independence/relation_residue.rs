//! Compare uncertified relation effects across the two raw applied images.
use super::{Denial, ObservedFact as Fact};
use crate::domain_computation::primary_graph::application_attempt::WorthQueryApplicationObservedRelation;
use worth_relational::facade::identity::{EntityId, RelationId};

pub(super) fn uncovered_residue_equal(
    overlay: &worth_relational::facade::mvcc::RelationalCoupledChainOverlay,
    runtime: &worth_relational::facade::runtime::RelationalRuntime,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    snapshot: &worth_relational::facade::snapshots::SnapshotHandle,
    applied: &worth_relational::facade::runtime::RelationalPinnedRead<
        worth_relational::facade::runtime::RelationalAppliedCandidateReadIdentity,
    >,
    fact: &Fact,
) -> Result<bool, Denial> {
    use crate::domain_computation::primary_graph::application_attempt::fact::image::FactReadImage;
    let image = |applied| FactReadImage {
        runtime,
        before: snapshot,
        applied: Some(applied),
    };
    let (current, head) = (image(applied), image(overlay.head_pre_pin()));
    Ok(match fact {
        Fact::Relation {
            relation_kind,
            from,
            to,
            ..
        } if overlay.covers(*from) || overlay.covers(*to) => {
            let residue = |image: &FactReadImage<'_>| -> Result<Vec<_>, Denial> {
                let mut list = image.relations(execution, *relation_kind, *from, *to)?;
                list.retain(|id| !overlay.covers_relation(*id));
                Ok(list)
            };
            residue(&current)? == residue(&head)?
        }
        Fact::Adjacency {
            relation_kind,
            anchor,
            direction,
            maximum_work_units,
            ..
        } => {
            let read = |image: &FactReadImage<'_>| {
                image.adjacency(
                    execution,
                    *relation_kind,
                    *anchor,
                    *direction,
                    *maximum_work_units,
                )
            };
            adjacency_residue_equal(
                read(&current)?,
                read(&head)?,
                overlay.covers(*anchor),
                |id| overlay.covers(id),
                |id| overlay.covers_relation(id),
            )
        }
        // No chain record on the list: nothing a chain delete could reach.
        _ => true,
    })
}

fn adjacency_residue_equal(
    current: Option<Vec<WorthQueryApplicationObservedRelation>>,
    head: Option<Vec<WorthQueryApplicationObservedRelation>>,
    anchored: bool,
    covers_entity: impl Fn(EntityId) -> bool,
    covers_relation: impl Fn(RelationId) -> bool,
) -> bool {
    let (Some(mut current), Some(mut head)) = (current, head) else {
        return false;
    };
    let in_residue = |edge: &WorthQueryApplicationObservedRelation| {
        !covers_relation(edge.relation_id)
            && (anchored || covers_entity(edge.from) || covers_entity(edge.to))
    };
    current.retain(in_residue);
    head.retain(in_residue);
    current == head
}

#[cfg(test)]
mod tests {
    use super::*;
    use worth_relational::facade::identity::PartitionId;

    #[test]
    fn a_missing_incident_edge_requires_certification_by_the_overlay() {
        let partition = PartitionId::main();
        let written = EntityId::new(partition, 1, 1);
        let anchor = EntityId::new(partition, 2, 1);
        let unrelated = EntityId::new(partition, 3, 1);
        let retired = WorthQueryApplicationObservedRelation {
            relation_id: RelationId::new(partition, 1, 1),
            from: written,
            to: anchor,
        };
        let added = WorthQueryApplicationObservedRelation {
            relation_id: RelationId::new(partition, 2, 1),
            from: unrelated,
            to: anchor,
        };

        let equal = |certified| {
            adjacency_residue_equal(
                Some(vec![added.clone()]),
                Some(vec![retired.clone()]),
                false,
                |id| id == written,
                |id| certified && id == retired.relation_id,
            )
        };
        assert!(!equal(false), "an uncertified cascade must be detected");
        assert!(equal(true), "the overlay restores a certified retirement");
    }
}
