//! A name never outlives its holder across a merge or a replay: a name
//! given to an entity or an edge the other side removed (by deleting an
//! endpoint, or unrelating an edge both of whose ends live) conflicts with
//! that removal, whichever keys the replayed commit wrote (a replayed
//! removal of an edge the branch named since included), and one preview
//! shows every conflict a delete meets.

use worth_home::{MergeOptions, Receipt, ReplayActor};
use worth_id::EntityId;
use worth_relational::{
    ConflictKind, Error, NameInput, NameSelection, NameSpec, NamingBatch, OfEntity, OfRelation,
    PersistentName, RelationEdge, Resolutions, ResolvedName, Side, MAIN,
};

use super::merge_deleted_entity_ties::{delete, fork, merge_resolving, on};
use super::part_graph::{blank, Parts, ADMIN, LINK, PARTS};
use super::unbounded_work;

fn spec(occurrence: &str) -> NameSpec {
    NameSpec::new(PARTS, occurrence.as_bytes())
}

/// Names `edge` on `branch`; answers the name and the commit's receipt.
fn name_edge(
    parts: &Parts,
    branch: worth_id::BranchId,
    edge: RelationEdge,
) -> (PersistentName<OfRelation>, Receipt) {
    parts
        .home
        .act(branch, |tx| {
            let mut batch = NamingBatch::<OfRelation>::new();
            batch.birth(edge, spec("seam"));
            Ok(tx.name(&batch)?[0][0])
        })
        .unwrap()
}

fn retired<K: worth_relational::NameKind>(parts: &Parts, name: PersistentName<K>) -> bool {
    let view = parts.home.view(MAIN, ADMIN, None).unwrap();
    let resolved = view.resolve(name, NameSelection::Exact).unwrap();
    matches!(resolved, ResolvedName::Retired { .. })
}

fn conflicted(outcome: Result<Receipt, Error>, conflicts: usize) {
    assert!(
        matches!(outcome, Err(Error::MergeConflicts { conflicts: found }) if found == conflicts),
        "expected {conflicts} conflicts: {outcome:?}"
    );
}

/// Two parts and an edge between them, committed on `MAIN`.
fn linked(parts: &Parts) -> (EntityId, EntityId, RelationEdge) {
    let [from, to] = parts.parts(2)[..] else {
        unreachable!()
    };
    on(parts, MAIN, |tx| tx.relate(LINK, from, to));
    (from, to, RelationEdge::new(LINK, from, to))
}

#[test]
fn cherry_picking_a_name_onto_a_deleted_entity_is_a_conflict() {
    let parts = Parts::new(blank());
    let [doomed] = parts.parts(1)[..] else {
        unreachable!()
    };
    let side = fork(&parts);
    let named = on(&parts, side, |tx| {
        tx.name_entity(doomed, &spec("doomed")).map(drop)
    });
    delete(&parts, MAIN, doomed);
    conflicted(
        parts
            .home
            .cherry_pick(MAIN, named.commit().unwrap(), ReplayActor::System, None),
        1,
    );
}

#[test]
fn reverting_a_retire_after_its_holder_was_deleted_is_a_conflict() {
    let parts = Parts::new(blank());
    let [doomed] = parts.parts(1)[..] else {
        unreachable!()
    };
    let name = parts.act(|tx| Ok(tx.name_entity(doomed, &spec("doomed"))?.0));
    let retire = on(&parts, MAIN, |tx| {
        let mut batch = NamingBatch::<OfEntity>::new();
        batch.retire(NameInput::Existing(name));
        tx.name(&batch).map(drop)
    });
    delete(&parts, MAIN, doomed);
    conflicted(
        parts
            .home
            .revert_commit(MAIN, retire.commit().unwrap(), ReplayActor::System, None),
        1,
    );
    assert!(retired(&parts, name));
}

#[test]
fn naming_an_edge_against_a_deleted_endpoint_conflicts_in_a_merge_and_a_cherry_pick() {
    let parts = Parts::new(blank());
    let (_, to, edge) = linked(&parts);
    let side = fork(&parts);
    let (_, named) = name_edge(&parts, side, edge);
    delete(&parts, MAIN, to);
    conflicted(
        parts
            .home
            .cherry_pick(MAIN, named.commit().unwrap(), ReplayActor::System, None),
        1,
    );
    let merged = parts
        .home
        .merge_branch(MAIN, side, &MergeOptions::default(), None);
    conflicted(merged, 1);
}

#[test]
fn naming_an_edge_against_its_unrelate_conflicts_and_retires() {
    let parts = Parts::new(blank());
    let (from, to, edge) = linked(&parts);
    let side = fork(&parts);
    let (name, _) = name_edge(&parts, side, edge);
    on(&parts, MAIN, |tx| tx.unrelate(LINK, from, to));
    assert_eq!(
        merge_resolving(&parts, side, Side::Target),
        ConflictKind::ModifyDelete
    );
    assert!(retired(&parts, name), "a live name on a removed edge");
}

#[test]
fn an_edge_added_and_named_against_a_deleted_endpoint_shows_both_conflicts_at_once() {
    let parts = Parts::new(blank());
    let [from, doomed] = parts.parts(2)[..] else {
        unreachable!()
    };
    let side = fork(&parts);
    let edge = RelationEdge::new(LINK, from, doomed);
    on(&parts, MAIN, |tx| tx.relate(LINK, from, doomed));
    let (name, _) = name_edge(&parts, MAIN, edge);
    delete(&parts, side, doomed);
    let preview = parts
        .home
        .preview_merge(MAIN, side, &Resolutions::new(), &unbounded_work())
        .unwrap();
    assert_eq!(preview.conflicts.len(), 2, "{:?}", preview.conflicts);
    let mut resolutions = Resolutions::new();
    for conflict in &preview.conflicts {
        assert_eq!(conflict.kind(), ConflictKind::ModifyDelete);
        resolutions.choose(conflict, Side::Source);
    }
    let options = MergeOptions {
        resolutions,
        ..MergeOptions::default()
    };
    parts.home.merge_branch(MAIN, side, &options, None).unwrap();
    let mut tx = parts.home.begin(MAIN, None).unwrap();
    assert_eq!(tx.targets(LINK, from).unwrap(), Vec::new());
    assert!(retired(&parts, name));
}

/// Replays the edge removal `removal` makes on a fork of `MAIN` (by
/// `replay`) after `MAIN` named the edge; the replay refuses on the name
/// and leaves it live.
fn replayed_removal(
    removal: impl FnOnce(&Parts, worth_id::BranchId, EntityId, EntityId) -> Receipt,
    replay: impl FnOnce(&Parts, worth_id::CommitId) -> Result<Receipt, Error>,
) {
    let parts = Parts::new(blank());
    let (from, to, edge) = linked(&parts);
    let side = fork(&parts);
    let removed = removal(&parts, side, from, to);
    let (name, _) = name_edge(&parts, MAIN, edge);
    conflicted(replay(&parts, removed.commit().unwrap()), 1);
    assert!(!retired(&parts, name), "a refused replay changed nothing");
}

#[test]
fn cherry_picking_an_unrelate_onto_a_named_edge_is_a_conflict() {
    replayed_removal(
        |parts, side, from, to| on(parts, side, |tx| tx.unrelate(LINK, from, to)),
        |parts, commit| {
            parts
                .home
                .cherry_pick(MAIN, commit, ReplayActor::System, None)
        },
    );
}

#[test]
fn cherry_picking_an_endpoint_delete_onto_a_named_edge_is_a_conflict() {
    replayed_removal(
        |parts, side, _, to| delete(parts, side, to),
        |parts, commit| {
            parts
                .home
                .cherry_pick(MAIN, commit, ReplayActor::System, None)
        },
    );
}

#[test]
fn reverting_the_relate_of_an_edge_named_since_is_a_conflict() {
    let parts = Parts::new(blank());
    let [from, to] = parts.parts(2)[..] else {
        unreachable!()
    };
    let related = on(&parts, MAIN, |tx| tx.relate(LINK, from, to));
    let (name, _) = name_edge(&parts, MAIN, RelationEdge::new(LINK, from, to));
    conflicted(
        parts
            .home
            .revert_commit(MAIN, related.commit().unwrap(), ReplayActor::System, None),
        1,
    );
    assert!(!retired(&parts, name), "a refused revert changed nothing");
}

#[test]
fn reapplying_an_undone_merge_that_named_an_edge_since_unrelated_is_a_conflict() {
    let parts = Parts::new(blank());
    let (from, to, edge) = linked(&parts);
    let side = fork(&parts);
    let (name, _) = name_edge(&parts, side, edge);
    parts.parts(1);
    let merged = parts
        .home
        .merge_branch(MAIN, side, &MergeOptions::default(), None)
        .unwrap();
    parts
        .home
        .undo(&parts.home.expected_head(MAIN).unwrap(), None)
        .unwrap();
    on(&parts, MAIN, |tx| tx.unrelate(LINK, from, to));
    let reapplied =
        parts
            .home
            .reapply_undone_merge(MAIN, merged.commit().unwrap(), ReplayActor::System, None);
    conflicted(reapplied, 1);
    let mut tx = parts.home.begin(MAIN, None).unwrap();
    assert_eq!(tx.targets(LINK, from).unwrap(), Vec::new());
    let view = parts.home.view(MAIN, ADMIN, None).unwrap();
    assert!(
        view.resolve(name, NameSelection::Exact).is_err(),
        "a refused reapply left the edge's name on MAIN"
    );
}
