//! Names under a merge with several best common ancestors.

use worth_authz::Ability;
use worth_home::{ForkNote, Home, MergeOptions};
use worth_id::{BranchId, ScopeKey};
use worth_relational::{DurabilityPolicy, NameSpec, Resolutions, Side, MAIN};

use super::fixture::unbounded_work;
use super::fixture::{admit, home, labelled, principal, NAMES};

fn fork(home: &Home) -> BranchId {
    home.fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap()
}

/// Both branches delete one named entity, at different clocks, and each
/// merges the other's deletion.
#[test]
fn a_name_both_branches_retired_stays_retired_across_a_criss_cross() {
    let home = home();
    let node = labelled(&home, "x", 0);
    let name = home
        .act(MAIN, |tx| tx.name_entity(node, &NameSpec::new(NAMES, b"x")))
        .unwrap()
        .0
         .0;
    let right = fork(&home);
    labelled(&home, "later", 0);
    home.act(MAIN, |tx| tx.delete(node)).unwrap();
    let left_one = fork(&home);
    home.act(right, |tx| tx.delete(node)).unwrap();
    let plain = MergeOptions::default();
    home.merge_branch(MAIN, right, &plain, None).unwrap();
    home.merge_branch(right, left_one, &plain, None).unwrap();

    let preview = home
        .preview_merge(MAIN, right, &Resolutions::new(), &unbounded_work())
        .unwrap();
    assert!(preview.conflicts.is_empty(), "{:?}", preview.conflicts);
    home.merge_branch(MAIN, right, &plain, None).unwrap();
    let lineage = home.begin(MAIN, None).unwrap().lineage(name).unwrap();
    assert!(!lineage.is_live());
}

/// Each branch moves the entity to a scope of its own and keeps its own
/// move when it merges the other's. Where the entity belongs is the one
/// thing left to choose; its name follows it.
#[test]
fn a_name_follows_the_scope_chosen_for_its_holder_across_a_criss_cross() {
    let home = home();
    let node = labelled(&home, "x", 0);
    let name = home
        .act(MAIN, |tx| tx.name_entity(node, &NameSpec::new(NAMES, b"x")))
        .unwrap()
        .0
         .0;
    let right = fork(&home);
    let [left_scope, right_scope] = [
        ScopeKey::__from_raw_storage(2),
        ScopeKey::__from_raw_storage(3),
    ];
    let readers = [(1, left_scope, false), (2, right_scope, true)];
    for (reader, scope, _) in readers {
        admit(&home, principal(reader), scope, &[Ability::Read]);
    }
    home.act(MAIN, |tx| tx.move_scope(node, left_scope))
        .unwrap();
    let left_one = fork(&home);
    home.act(right, |tx| tx.move_scope(node, right_scope))
        .unwrap();
    merge_choosing(&home, (MAIN, right), Side::Target);
    merge_choosing(&home, (right, left_one), Side::Target);

    merge_choosing(&home, (MAIN, right), Side::Source);
    let mut read = home.begin(MAIN, None).unwrap();
    assert_eq!(read.scope_of(node).unwrap(), Some(right_scope));
    assert!(read.lineage(name).unwrap().is_live());
    for (reader, _, reads) in readers {
        let view = home.view(MAIN, principal(reader), None).unwrap();
        let lineage = view.lineage_of(node).unwrap();
        assert_eq!(lineage.map(|seen| seen.name), reads.then_some(name));
    }
}

/// Merges, settling the one conflict there is toward `side`.
fn merge_choosing(home: &Home, (into, from): (BranchId, BranchId), side: Side) {
    let preview = home
        .preview_merge(into, from, &Resolutions::new(), &unbounded_work())
        .unwrap();
    let [conflict] = preview.conflicts.as_slice() else {
        panic!("one conflict, of the holder: {:?}", preview.conflicts);
    };
    let mut options = MergeOptions::default();
    options.resolutions.choose(conflict, side);
    home.merge_branch(into, from, &options, None).unwrap();
}
