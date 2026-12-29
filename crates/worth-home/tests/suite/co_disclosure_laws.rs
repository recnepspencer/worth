//! The laws that keep a class disclosed together. A cell takes no grant or
//! deny of its own; it points at exactly one sheet, in its sheet's scope
//! and cluster, wherever it moves, and moves with its sheet; and a cluster
//! holding a sheet holds no other sheet and no row of another table.

use worth_authz::{Ability, Grant, GrantTarget, Rights};
use worth_id::{EntityId, ScopeKey, TableId};
use worth_relational::{Error, Tx, MAIN};
use worth_value::GraphBreach;

use super::co_disclosure_world::{cell, World, CELLS, HIDDEN, LOOSE};
use super::fixture::unbounded_work;
use super::fixture::SCOPE;

const READER: EntityId = EntityId::new(TableId::new(95), 1, 0);

fn grant_id(slot: u64) -> EntityId {
    EntityId::new(TableId::new(94), slot, 0)
}

/// What committing `action` on a world holding one cell on sheet 1 answers.
fn after(action: impl FnOnce(&mut Tx, EntityId) -> Result<(), Error>) -> Result<(), Error> {
    let world = World::new();
    let placed = world.act(|tx| cell(tx, 1, SCOPE, 1));
    world
        .home
        .act(MAIN, |tx| action(tx, placed))
        .map(|(result, _)| result)
}

fn breach(result: Result<(), Error>) -> Option<GraphBreach> {
    match result {
        Err(Error::Law { law, .. }) => Some(law),
        _ => None,
    }
}

#[test]
fn a_grant_or_deny_naming_a_cell_is_refused_and_one_naming_its_sheet_is_kept() {
    let read = Rights::of(&[Ability::Read]);
    for grant in [Grant::allow, Grant::deny] {
        let refused = after(|tx, placed| {
            tx.grant(&grant(
                grant_id(1),
                READER,
                read,
                GrantTarget::Entity(placed),
            ))
        });
        assert!(
            matches!(refused, Err(Error::CoDisclosedGrant { .. })),
            "{refused:?}"
        );
        let sheet = GrantTarget::Entity(CELLS.owner_of(1));
        let kept = after(|tx, _| tx.grant(&grant(grant_id(2), READER, read, sheet)));
        assert!(kept.is_ok(), "{kept:?}");
    }
}

#[test]
fn a_cell_must_point_at_exactly_one_sheet_for_as_long_as_it_lives() {
    let unowned = after(|tx, _| tx.create(CELLS.child, 1, SCOPE).map(drop));
    assert_eq!(breach(unowned), Some(GraphBreach::Cardinality));
    let orphaned = after(|tx, placed| tx.unrelate(CELLS.via, placed, CELLS.owner_of(1)));
    assert_eq!(breach(orphaned), Some(GraphBreach::Cardinality));
    let deleted = after(|tx, placed| tx.delete(placed).map(drop));
    assert!(deleted.is_ok(), "a cell leaves with its edge: {deleted:?}");
}

/// Moves cell `entity` of sheet 1 to `cluster` and `scope`, still on
/// sheet 1: its edge row stands as it was, so no relation law re-checks it.
fn moved(tx: &mut Tx, entity: EntityId, cluster: u64, scope: ScopeKey) -> Result<(), Error> {
    tx.delete(entity)?;
    tx.insert(entity, cluster, scope)?;
    tx.relate(CELLS.via, entity, CELLS.owner_of(1))
}

#[test]
fn a_cell_moved_apart_from_its_sheet_is_refused() {
    let elsewhere = after(|tx, placed| moved(tx, placed, 3, SCOPE));
    assert_eq!(breach(elsewhere), Some(GraphBreach::SamePartition));
    let rescoped = after(|tx, placed| moved(tx, placed, 1, HIDDEN));
    assert_eq!(breach(rescoped), Some(GraphBreach::CrossContext));
}

#[test]
fn a_sheet_moves_with_its_cells_and_none_stays_behind_pointing_at_it() {
    let world = World::new();
    let placed = world.act(|tx| cell(tx, 1, SCOPE, 1));
    let sheet = CELLS.owner_of(1);
    let together = world.home.act(MAIN, |tx| {
        for entity in [placed, sheet] {
            tx.delete(entity)?;
            tx.insert(entity, 4, SCOPE)?;
        }
        tx.relate(CELLS.via, placed, sheet)
    });
    assert!(together.is_ok(), "{together:?}");
    // Moving the sheet takes its cells with it; one placed back where the
    // sheet was is refused.
    let behind = world.home.act(MAIN, |tx| {
        tx.delete(sheet)?;
        tx.insert(sheet, 6, SCOPE)?;
        tx.insert(placed, 4, SCOPE)?;
        tx.relate(CELLS.via, placed, sheet)
    });
    assert_eq!(breach(behind.map(drop)), Some(GraphBreach::SamePartition));
}

#[test]
fn a_cluster_holding_a_sheet_admits_no_other_sheet_and_no_row_of_another_table() {
    let loose = after(|tx, _| tx.create(LOOSE, 1, SCOPE).map(drop));
    assert_eq!(breach(loose), Some(GraphBreach::SamePartition));
    let second = after(|tx, _| tx.insert(EntityId::new(CELLS.owner, 99, 0), 1, SCOPE));
    assert_eq!(breach(second), Some(GraphBreach::SamePartition));
    let foreign_cell = after(|tx, _| {
        let cell = tx.create(CELLS.child, 1, SCOPE)?;
        let other = CELLS.owner_of(2);
        tx.insert(other, 2, SCOPE)?;
        tx.relate(CELLS.via, cell, other)
    });
    assert_eq!(breach(foreign_cell), Some(GraphBreach::SamePartition));
    let sheet_on_loose = after(|tx, _| {
        tx.create(LOOSE, 5, SCOPE)?;
        cell(tx, 5, SCOPE, 1).map(drop)
    });
    assert_eq!(breach(sheet_on_loose), Some(GraphBreach::SamePartition));
}

#[test]
fn a_merge_or_revert_cannot_restore_loose_rows_beside_a_new_owner() {
    use worth_home::{ForkNote, MergeOptions, ReplayActor};
    use worth_relational::DurabilityPolicy;

    let world = World::new();
    let home = &world.home;
    let loose = EntityId::new(LOOSE, u64::MAX, u32::MAX);
    world.act(|tx| tx.insert(loose, 0, SCOPE));
    world.act(|tx| tx.delete(loose));
    let removed = home.branch(MAIN).unwrap().head();
    let fork = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    home.act(fork, |tx| tx.insert(loose, 0, SCOPE)).unwrap();
    world.act(|tx| {
        cell(tx, 0, SCOPE, 1)?;
        cell(tx, 0, SCOPE, 2)
    });
    let before = home.branch(MAIN).unwrap().head();
    let merge = || home.merge_branch(MAIN, fork, &MergeOptions::default(), None);
    let revert = home.revert_commit(MAIN, removed, ReplayActor::System, None);
    for result in [revert, merge()] {
        assert_eq!(breach(result.map(drop)), Some(GraphBreach::SamePartition));
        assert_eq!(home.branch(MAIN).unwrap().head(), before);
    }
    world.act(|tx| tx.delete(CELLS.owner_of(0)));
    merge().unwrap();
    assert!(home.begin(MAIN, None).unwrap().exists(loose).unwrap());
}

#[test]
fn repeated_checks_still_validate_the_last_child_and_the_final_cluster() {
    use worth_relational::{ConflictReason, RESERVED_CLUSTERS};

    let world = World::new();
    let last = RESERVED_CLUSTERS - 1;
    let mut tx = world.home.begin(MAIN, None).unwrap();
    cell(&mut tx, last, SCOPE, 1).unwrap();
    let child = cell(&mut tx, last, SCOPE, 2).unwrap();
    tx.check(&unbounded_work()).unwrap();
    let owner = CELLS.owner_of(last);
    tx.unrelate(CELLS.via, child, owner).unwrap();
    assert_eq!(
        breach(tx.check(&unbounded_work())),
        Some(GraphBreach::Cardinality)
    );
    tx.relate(CELLS.via, child, owner).unwrap();
    tx.check(&unbounded_work()).unwrap();
    // The other writer fills an empty exclusion range after it was checked.
    world.act(|other| other.create(LOOSE, last, SCOPE));
    assert!(matches!(
        world.home.commit(tx).into_result(),
        Err(Error::Conflict(ConflictReason::ReadSetChanged))
    ));
}
