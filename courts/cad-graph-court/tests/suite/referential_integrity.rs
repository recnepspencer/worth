//! Every commit passes the referential-integrity gate after its last
//! write: an action that would leave a live name on a holder its branch
//! lacks is refused whole, so no such name ever reaches a merge.

use worth_id::EntityId;
use worth_relational::{Error, NameSpec, NamingBatch, OfRelation, RelationEdge, MAIN};

use super::merge_deleted_entity_ties::fork;
use super::part_graph::{blank, Parts, LINK, PARTS};

fn spec(occurrence: &str) -> NameSpec {
    NameSpec::new(PARTS, occurrence.as_bytes())
}

fn dangling_at(outcome: Result<impl std::fmt::Debug, Error>, at: EntityId) {
    assert!(
        matches!(outcome, Err(Error::DanglingReference { entity, .. }) if entity == at),
        "expected a dangling reference at {at:?}: {outcome:?}"
    );
}

#[test]
fn naming_an_entity_the_branch_never_placed_is_refused() {
    let parts = Parts::new(blank());
    let [placed] = parts.parts(1)[..] else {
        unreachable!()
    };
    let ghost = EntityId::new(placed.table(), placed.slot() ^ 1, 0);
    let side = fork(&parts);
    let outcome = parts
        .home
        .act(side, |tx| Ok(tx.name_entity(ghost, &spec("ghost"))?.0));
    dangling_at(outcome, ghost);
}

#[test]
fn naming_an_edge_its_endpoints_never_formed_is_refused() {
    let parts = Parts::new(blank());
    let [from, to] = parts.parts(2)[..] else {
        unreachable!()
    };
    let outcome = parts.home.act(MAIN, |tx| {
        let mut batch = NamingBatch::<OfRelation>::new();
        batch.birth(RelationEdge::new(LINK, from, to), spec("seam"));
        Ok(tx.name(&batch)?[0][0])
    });
    dangling_at(outcome, from);
}
