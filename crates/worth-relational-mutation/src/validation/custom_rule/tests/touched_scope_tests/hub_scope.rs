use super::*;
use crate::contracts::identity::data::record_ids::{EntityId, RelationId};

pub(super) fn edges(degree: usize) -> Vec<(usize, usize, KindId)> {
    (1..degree)
        .map(|neighbor| (0, neighbor, KindId(2)))
        .chain([(0, degree, KindId(3))])
        .collect()
}

pub(super) fn assert_explicit_hub_reads(
    planner: &CustomInvariantScopePlanner<'_>,
    reachable: &[EntityId],
    relations: &[RelationId],
) {
    let shared = reachable[0];
    let (&forbidden, allowed) = relations.split_last().unwrap();
    let view = planner.relations();
    let walk = view.walk_outgoing_from(&[shared], KindId(2)).unwrap();
    assert_eq!(
        walk.steps()
            .iter()
            .map(|step| step.entity)
            .collect::<Vec<_>>(),
        reachable
    );
    assert_eq!(
        walk.relations()
            .iter()
            .map(|record| record.relation_id)
            .collect::<Vec<_>>(),
        allowed
    );
    assert_eq!(
        view.relation(forbidden),
        Err(StructuralReadError::OutsideDeclaredAccess)
    );

    // An explicit wide bounded walk can still spend the original
    // neighborhood-derived quota when the direct footprint runs out.
    let bounded = planner
        .traversal()
        .walk_outgoing_from(&[shared], 1)
        .unwrap();
    assert_eq!(bounded.visited_entities(), reachable);
    assert_eq!(bounded.traversed_relations(), allowed);
}
