//! A merge never lands an aspect row on an entity the other side deleted:
//! one side deleting an entity while the other adds or rewrites one of its
//! aspects is a conflict the merge surfaces, never an orphaned row.

use cad_graph_court::reader;
use worth_home::{ForkNote, Home, MergeOptions};
use worth_id::{BranchId, EntityId};
use worth_relational::{ConflictKind, DurabilityPolicy, Error, Resolutions, Side, MAIN};
use worth_store::RamDisk;
use worth_value::Value;

use super::excel_derived::{cell, chase, home, int, sheet, Calls, POINTS, VALUE};
use super::unbounded_work;

/// A sheet with `doomed` and `other` on MAIN and a fork of it.
fn forked() -> (Home, BranchId, [EntityId; 2]) {
    let home = home(sheet((&Calls::default(), chase), None), &RamDisk::new());
    let (cells, _) = home
        .act(MAIN, |tx| {
            reader(tx)?;
            Ok([cell(tx, 1, 1)?, cell(tx, 2, 2)?])
        })
        .unwrap();
    let fork = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    (home, fork, cells)
}

fn points(home: &Home, branch: BranchId, [doomed, other]: [EntityId; 2]) {
    home.act(branch, |tx| {
        tx.put(doomed, POINTS, vec![Value::Entity(other)])
    })
    .unwrap();
}

fn survivors(home: &Home, [doomed, other]: [EntityId; 2]) {
    let mut tx = home.begin(MAIN, None).unwrap();
    assert!(!tx.exists(doomed).unwrap());
    assert_eq!(tx.get(other, VALUE).unwrap(), Some(int(2)));
}

#[test]
fn deleting_an_entity_against_an_added_aspect_is_a_merge_conflict() {
    let (home, fork, cells) = forked();
    home.act(MAIN, |tx| tx.delete(cells[0]).map(drop)).unwrap();
    points(&home, fork, cells);
    let merged = home.merge_branch(MAIN, fork, &MergeOptions::default(), None);
    assert!(
        matches!(merged, Err(Error::MergeConflicts { conflicts: 1 })),
        "the merge landed an aspect on a deleted entity: {merged:?}"
    );
    survivors(&home, cells);
}

#[test]
fn an_aspect_added_against_a_merged_in_delete_is_a_merge_conflict() {
    let (home, fork, cells) = forked();
    points(&home, MAIN, cells);
    home.act(fork, |tx| tx.delete(cells[0]).map(drop)).unwrap();
    let preview = home
        .preview_merge(MAIN, fork, &Resolutions::default(), &unbounded_work())
        .unwrap();
    let [conflict] = preview.conflicts[..] else {
        panic!("one conflict: {:?}", preview.conflicts);
    };
    assert_eq!(
        (conflict.entity(), conflict.kind()),
        (cells[0], ConflictKind::ModifyDelete)
    );
    let mut resolutions = Resolutions::new();
    resolutions.choose(&conflict, Side::Source);
    let options = MergeOptions {
        resolutions,
        ..MergeOptions::default()
    };
    home.merge_branch(MAIN, fork, &options, None).unwrap();
    survivors(&home, cells);
}
