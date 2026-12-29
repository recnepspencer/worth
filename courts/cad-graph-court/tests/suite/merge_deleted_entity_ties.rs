//! An entity a merge or a replay deletes takes everything tied to it: its
//! derived outputs go with it, and an aspect, an edge (from either end) or
//! a name the other side still gives it is a conflict, never a row left on
//! a dead entity, whichever keys the replayed commit wrote. Resolving that
//! conflict toward the modifying side restores the entity whole.

use worth_home::{ForkNote, MergeOptions, Receipt, ReplayActor};
use worth_id::{BranchId, EntityId};
use worth_relational::{
    ConflictKind, DurabilityPolicy, Error, NameSelection, NameSpec, Resolutions, ResolvedName,
    Side, Tx, MAIN,
};
use worth_value::Value;

use super::part_graph::{blank, Parts, ADMIN, BOX, LABELS_IN, LINK, PARTS, ROOT, SEEN, SHAPE};
use super::unbounded_work;

pub(super) fn fork(parts: &Parts) -> BranchId {
    parts
        .home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap()
}

pub(super) fn on(
    parts: &Parts,
    branch: BranchId,
    action: impl FnOnce(&mut Tx) -> Result<(), Error>,
) -> Receipt {
    parts.home.act(branch, action).unwrap().1
}

pub(super) fn delete(parts: &Parts, branch: BranchId, entity: EntityId) -> Receipt {
    on(parts, branch, |tx| tx.delete(entity).map(drop))
}

fn boxed(parts: &Parts, branch: BranchId, entity: EntityId) -> Receipt {
    on(parts, branch, |tx| {
        tx.put(entity, BOX, vec![Value::Int(0); 6])
    })
}

/// Rows in `cluster` on `MAIN`.
fn rows(parts: &Parts, cluster: u64) -> u64 {
    parts
        .home
        .begin(MAIN, None)
        .unwrap()
        .cluster_rows(cluster)
        .unwrap()
}

/// The one conflict merging `from` into `MAIN` would meet, then the merge
/// with it resolved for `side`.
pub(super) fn merge_resolving(parts: &Parts, from: BranchId, side: Side) -> ConflictKind {
    let preview = parts
        .home
        .preview_merge(MAIN, from, &Resolutions::new(), &unbounded_work())
        .unwrap();
    let [conflict] = preview.conflicts[..] else {
        panic!("one conflict: {:?}", preview.conflicts);
    };
    let mut resolutions = Resolutions::new();
    resolutions.choose(&conflict, side);
    let options = MergeOptions {
        resolutions,
        ..MergeOptions::default()
    };
    parts.home.merge_branch(MAIN, from, &options, None).unwrap();
    conflict.kind()
}

#[test]
fn a_merged_in_delete_takes_the_entitys_derived_output_with_it() {
    let parts = Parts::new(blank());
    let [root] = parts.parts(1)[..] else {
        unreachable!()
    };
    let label = parts.label_in(root, 1);
    assert_eq!(
        rows(&parts, 1),
        4,
        "the assembly's presence, and the label's presence, root and output"
    );
    let side = fork(&parts);
    delete(&parts, side, label);
    on(&parts, MAIN, |tx| tx.put(root, SHAPE, vec![Value::Int(2)]));
    parts
        .home
        .merge_branch(MAIN, side, &MergeOptions::default(), None)
        .unwrap();
    assert_eq!(rows(&parts, 1), 1, "a derived output outlived its entity");
}

#[test]
fn reverting_a_create_and_cherry_picking_a_delete_take_the_derived_output() {
    let parts = Parts::new(blank());
    let [root, other] = parts.parts(2)[..] else {
        unreachable!()
    };
    let created = parts.home.act(MAIN, |tx| {
        let label = LABELS_IN.create(tx, 1, SEEN)?;
        tx.put(label, ROOT, vec![Value::Entity(root)])
            .map(|()| label)
    });
    let (_, created) = created.unwrap();
    on(&parts, MAIN, |tx| tx.put(other, SHAPE, vec![Value::Int(3)]));
    parts
        .home
        .revert_commit(MAIN, created.commit().unwrap(), ReplayActor::System, None)
        .unwrap();
    assert_eq!(rows(&parts, 1), 0, "a reverted create left its output");

    let relabel = parts.label_in(root, 1);
    let side = fork(&parts);
    let deleted = delete(&parts, side, relabel);
    on(&parts, MAIN, |tx| tx.put(other, SHAPE, vec![Value::Int(4)]));
    parts
        .home
        .cherry_pick(MAIN, deleted.commit().unwrap(), ReplayActor::System, None)
        .unwrap();
    assert_eq!(rows(&parts, 1), 1, "a cherry-picked delete left its output");
}

#[test]
fn cherry_picking_a_delete_onto_an_added_aspect_is_a_conflict() {
    let parts = Parts::new(blank());
    let [doomed] = parts.parts(1)[..] else {
        unreachable!()
    };
    let side = fork(&parts);
    let deleted = delete(&parts, side, doomed);
    boxed(&parts, MAIN, doomed);
    let picked = parts
        .home
        .cherry_pick(MAIN, deleted.commit().unwrap(), ReplayActor::System, None);
    assert!(
        matches!(picked, Err(Error::MergeConflicts { conflicts: 1 })),
        "the delete left the added aspect behind: {picked:?}"
    );
}

#[test]
fn cherry_picking_an_added_aspect_onto_a_delete_is_a_conflict() {
    let parts = Parts::new(blank());
    let [doomed] = parts.parts(1)[..] else {
        unreachable!()
    };
    let side = fork(&parts);
    let added = boxed(&parts, side, doomed);
    delete(&parts, MAIN, doomed);
    let picked = parts
        .home
        .cherry_pick(MAIN, added.commit().unwrap(), ReplayActor::System, None);
    assert!(
        matches!(picked, Err(Error::MergeConflicts { conflicts: 1 })),
        "the aspect landed on a deleted entity: {picked:?}"
    );
}

#[test]
fn an_edge_to_a_merged_in_delete_conflicts_and_leaves_no_half_edge() {
    let parts = Parts::new(blank());
    let [from, doomed] = parts.parts(2)[..] else {
        unreachable!()
    };
    let side = fork(&parts);
    on(&parts, MAIN, |tx| tx.relate(LINK, from, doomed));
    delete(&parts, side, doomed);
    assert_eq!(
        merge_resolving(&parts, side, Side::Source),
        ConflictKind::ModifyDelete
    );
    let mut tx = parts.home.begin(MAIN, None).unwrap();
    assert!(!tx.exists(doomed).unwrap());
    assert_eq!(
        tx.targets(LINK, from).unwrap(),
        Vec::new(),
        "a dangling half-edge"
    );
}

#[test]
fn a_name_given_to_a_merged_in_delete_conflicts_and_retires() {
    let parts = Parts::new(blank());
    let [doomed] = parts.parts(1)[..] else {
        unreachable!()
    };
    let side = fork(&parts);
    let name = parts.act(|tx| Ok(tx.name_entity(doomed, &NameSpec::new(PARTS, b"doomed"))?.0));
    delete(&parts, side, doomed);
    assert_eq!(
        merge_resolving(&parts, side, Side::Source),
        ConflictKind::ModifyDelete
    );
    let view = parts.home.view(MAIN, ADMIN, None).unwrap();
    let resolved = view.resolve(name, NameSelection::Exact).unwrap();
    assert!(
        matches!(resolved, ResolvedName::Retired { .. }),
        "a live name on a deleted entity: {resolved:?}"
    );
}

#[test]
fn keeping_the_modifying_side_restores_the_deleted_entity() {
    let parts = Parts::new(blank());
    let [doomed] = parts.parts(1)[..] else {
        unreachable!()
    };
    let side = fork(&parts);
    boxed(&parts, MAIN, doomed);
    delete(&parts, side, doomed);
    let mut resolutions = Resolutions::new();
    let preview = parts
        .home
        .preview_merge(MAIN, side, &resolutions, &unbounded_work())
        .unwrap();
    resolutions.choose(&preview.conflicts[0], Side::Target);
    let options = MergeOptions {
        resolutions,
        ..MergeOptions::default()
    };
    parts.home.merge_branch(MAIN, side, &options, None).unwrap();
    let mut view = parts.home.begin(MAIN, None).unwrap();
    assert!(
        view.exists(doomed).unwrap(),
        "the modified entity is restored"
    );
    assert_eq!(
        view.get(doomed, BOX).unwrap(),
        Some(vec![Value::Int(0); 6]),
        "with the edit that kept it"
    );
}
