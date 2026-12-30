//! Retirement clocks belong to a landing. A name's stored history and
//! the holder to which a revert would return it remain significant.

use worth_authz::Ability;
use worth_home::{ForkNote, Home, MergeOptions, ReplayActor};
use worth_id::{BranchId, CommitId, EntityId, ScopeKey};
use worth_relational::{
    ConflictKind, DurabilityPolicy, EntityName, Error, LineageOp, MergePosture, NameInput,
    NameSelection, NameSpec, NamingBatch, Resolutions, ResolvedName, MAIN,
};

use super::fixture::unbounded_work;
use super::fixture::{admit, home, on, principal, NAMES, NODE, SCOPE};

fn named(home: &Home, occurrence: &[u8]) -> (EntityId, EntityName) {
    home.act(MAIN, |tx| {
        let (node, name, _) = tx.create_named(NODE, 0, SCOPE, &NameSpec::new(NAMES, occurrence))?;
        Ok((node, name))
    })
    .unwrap()
    .0
}

fn ahead(home: &Home) -> BranchId {
    admit(home, principal(1), SCOPE, &[Ability::Read]);
    let fork = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    on(home, fork, "unrelated");
    assert!(next_clock(home, fork) > next_clock(home, MAIN));
    fork
}

fn next_clock(home: &Home, branch: BranchId) -> u64 {
    home.begin(branch, None).unwrap().commit_clock().unwrap()
}

fn retired(home: &Home, branch: BranchId, name: EntityName, at_commit: u64) {
    let view = home.view(branch, principal(1), None).unwrap();
    assert_eq!(
        view.resolve(name, NameSelection::Exact).unwrap(),
        ResolvedName::Retired { at_commit }
    );
}

fn retire(home: &Home, branch: BranchId, name: EntityName) -> CommitId {
    let mut batch = NamingBatch::new();
    batch.retire(NameInput::Existing(name));
    home.act(branch, |tx| tx.name(&batch))
        .unwrap()
        .1
        .commit()
        .unwrap()
}

fn pick_inverse(home: &Home, fork: BranchId, change: CommitId) {
    let inverse = home
        .revert_commit(fork, change, ReplayActor::System, None)
        .unwrap();
    home.cherry_pick(MAIN, inverse.commit().unwrap(), ReplayActor::System, None)
        .unwrap();
}

fn pick_deletion(home: &Home, fork: BranchId, node: EntityId, name: EntityName) -> CommitId {
    let source = next_clock(home, fork);
    let landing = next_clock(home, MAIN);
    let deletion = home
        .act(fork, |tx| tx.delete(node))
        .unwrap()
        .1
        .commit()
        .unwrap();
    home.cherry_pick(MAIN, deletion, ReplayActor::System, None)
        .unwrap();
    retired(home, fork, name, source);
    retired(home, MAIN, name, landing);
    deletion
}

#[test]
fn picking_a_deletion_then_its_inverse_restores_the_named_holder() {
    let home = home();
    let (node, name) = named(&home, b"root");
    let fork = ahead(&home);
    let deletion = pick_deletion(&home, fork, node, name);
    let deleted = home.view(MAIN, principal(1), None).unwrap();
    pick_inverse(&home, fork, deletion);
    let restored = home.view(MAIN, principal(1), None).unwrap();
    assert_eq!(restored.name_of(node).unwrap(), Some(name));
    assert_eq!(
        restored.resolve(name, NameSelection::Exact).unwrap(),
        ResolvedName::Exact(node)
    );
    assert!(!deleted.exists(node).unwrap());
}

#[test]
fn merging_the_fork_after_picking_its_deletion_keeps_the_target_clock() {
    let home = home();
    let (node, name) = named(&home, b"root");
    let fork = ahead(&home);
    let landing = next_clock(&home, MAIN);
    let source = next_clock(&home, fork);
    pick_deletion(&home, fork, node, name);
    home.merge_branch(MAIN, fork, &MergeOptions::default(), None)
        .unwrap();
    retired(&home, MAIN, name, landing);
    retired(&home, fork, name, source);
    assert!(!home.begin(MAIN, None).unwrap().exists(node).unwrap());
}

#[test]
fn independent_explicit_retirements_agree_and_the_inverse_restores_the_name() {
    let home = home();
    let (node, name) = named(&home, b"root");
    let fork = ahead(&home);
    let landing = next_clock(&home, MAIN);
    let change = retire(&home, fork, name);
    retire(&home, MAIN, name);
    on(&home, MAIN, "later");
    home.cherry_pick(MAIN, change, ReplayActor::System, None)
        .unwrap();
    retired(&home, MAIN, name, landing);
    home.merge_branch(MAIN, fork, &MergeOptions::default(), None)
        .unwrap();
    retired(&home, MAIN, name, landing);
    pick_inverse(&home, fork, change);
    assert_eq!(
        home.view(MAIN, principal(1), None)
            .unwrap()
            .name_of(node)
            .unwrap(),
        Some(name)
    );
}

#[test]
fn picked_name_merge_and_its_inverse_move_both_parent_claims_together() {
    let home = home();
    let (left, a) = named(&home, b"a");
    let (right, b) = named(&home, b"b");
    let result = on(&home, MAIN, "result");
    let fork = ahead(&home);
    let landing = next_clock(&home, MAIN);
    let mut batch = NamingBatch::new();
    batch.merge(
        &[a, b].map(NameInput::Existing),
        MergePosture::MintNew,
        result,
    );
    let (names, receipt) = home.act(fork, |tx| tx.name(&batch)).unwrap();
    let change = receipt.commit().unwrap();
    home.cherry_pick(MAIN, change, ReplayActor::System, None)
        .unwrap();
    home.merge_branch(MAIN, fork, &MergeOptions::default(), None)
        .unwrap();
    let merged = names[0][0];
    for name in [a, b] {
        let lineage = home.begin(MAIN, None).unwrap().lineage(name).unwrap();
        assert_eq!(lineage.op(), LineageOp::Merge);
        assert_eq!(lineage.successors(), [merged]);
    }
    // With no live successor, resolution exposes each parent's retirement.
    retire(&home, MAIN, merged);
    for name in [a, b] {
        retired(&home, MAIN, name, landing);
    }
    home.undo(&home.expected_head(MAIN).unwrap(), None).unwrap();
    pick_inverse(&home, fork, change);
    let view = home.view(MAIN, principal(1), None).unwrap();
    assert_eq!(view.name_of(left).unwrap(), Some(a));
    assert_eq!(view.name_of(right).unwrap(), Some(b));
    assert_eq!(view.name_of(result).unwrap(), None);
}

#[test]
fn keeping_an_edited_holder_restores_its_name_and_both_parents() {
    use super::fixture::{text, LABEL};
    use super::moved_entities::keeping;
    use worth_relational::Side;
    use worth_value::Value;

    for keeper in [Side::Source, Side::Target] {
        let home = home();
        let (_, a) = named(&home, b"a");
        let (_, b) = named(&home, b"b");
        let row = on(&home, MAIN, "joined");
        let mut batch = NamingBatch::new();
        batch.merge(&[a, b].map(NameInput::Existing), MergePosture::MintNew, row);
        let joined = home.act(MAIN, |tx| tx.name(&batch)).unwrap().0[0][0];
        let fork = ahead(&home);
        let (edit, delete) = match keeper {
            Side::Source => (fork, MAIN),
            Side::Target => (MAIN, fork),
        };
        home.act(edit, |tx| {
            tx.put(row, LABEL, vec![text("edited"), Value::Int(1)])
        })
        .unwrap();
        home.act(delete, |tx| tx.delete(row)).unwrap();
        let options = MergeOptions {
            resolutions: keeping(&home, fork, keeper),
            ..MergeOptions::default()
        };
        home.merge_branch(MAIN, fork, &options, None).unwrap();
        let view = home.view(MAIN, principal(1), None).unwrap();
        assert_eq!(view.name_of(row).unwrap(), Some(joined));
        for parent in [a, b] {
            assert_eq!(
                view.resolve(parent, NameSelection::Exact).unwrap(),
                ResolvedName::Exact(row)
            );
        }
        let mut parents = [a, b];
        parents.sort();
        assert_eq!(
            home.begin(MAIN, None)
                .unwrap()
                .lineage(joined)
                .unwrap()
                .parents(),
            parents
        );
    }
}

fn naming_conflict(home: &Home, fork: BranchId) {
    let preview = home
        .preview_merge(MAIN, fork, &Resolutions::new(), &unbounded_work())
        .unwrap();
    assert_eq!(preview.conflicts.len(), 1);
    assert_eq!(preview.conflicts[0].kind(), ConflictKind::Naming);
    let before = home.branch(MAIN).unwrap().head();
    assert!(matches!(
        home.merge_branch(MAIN, fork, &MergeOptions::default(), None),
        Err(Error::MergeConflicts { conflicts: 1 })
    ));
    assert_eq!(home.branch(MAIN).unwrap().head(), before);
}

#[test]
fn retirement_does_not_hide_a_different_last_holder() {
    let home = home();
    let (_, name) = named(&home, b"root");
    let other = on(&home, MAIN, "other");
    let fork = ahead(&home);
    let mut batch = NamingBatch::new();
    batch.preserve(NameInput::Existing(name), other);
    home.act(fork, |tx| tx.name(&batch)).unwrap();
    let change = retire(&home, fork, name);
    retire(&home, MAIN, name);
    naming_conflict(&home, fork);
    let before = home.branch(MAIN).unwrap().head();
    assert!(matches!(
        home.revert_commit(MAIN, change, ReplayActor::System, None),
        Err(Error::MergeConflicts { conflicts: 1 })
    ));
    assert_eq!(home.branch(MAIN).unwrap().head(), before);
}

#[test]
fn live_restores_with_different_retirement_histories_still_conflict() {
    let home = home();
    let (node, name) = named(&home, b"root");
    let fork = ahead(&home);
    for branch in [MAIN, fork] {
        let clock = next_clock(&home, branch);
        retire(&home, branch, name);
        retired(&home, branch, name, clock);
        home.act(branch, |tx| {
            tx.name_entity(node, &NameSpec::new(NAMES, b"root"))
        })
        .unwrap();
        let lineage = home.begin(branch, None).unwrap().lineage(name).unwrap();
        assert_eq!(lineage.op(), LineageOp::Restore);
        assert_eq!(lineage.target(), Some(node));
    }
    naming_conflict(&home, fork);
}

#[test]
fn the_same_retired_holder_in_different_scopes_is_a_conflict() {
    let home = home();
    let (node, name) = named(&home, b"root");
    let fork = ahead(&home);
    home.act(fork, |tx| {
        tx.delete(node)?;
        tx.insert(node, 0, ScopeKey::__from_raw_storage(2))?;
        tx.name_entity(node, &NameSpec::new(NAMES, b"root"))
    })
    .unwrap();
    retire(&home, fork, name);
    retire(&home, MAIN, name);
    naming_conflict(&home, fork);
}

#[test]
fn a_joined_history_carries_a_later_retirement_after_a_restore() {
    let home = home();
    let (node, name) = named(&home, b"root");
    retire(&home, MAIN, name);
    let fork = ahead(&home);
    home.act(fork, |tx| {
        tx.name_entity(node, &NameSpec::new(NAMES, b"root"))
    })
    .unwrap();
    let later = next_clock(&home, fork);
    retire(&home, fork, name);
    // Force a two-parent merge. Only the source changed the common retirement.
    on(&home, MAIN, "other");
    home.merge_branch(MAIN, fork, &MergeOptions::default(), None)
        .unwrap();
    retired(&home, MAIN, name, later);
}
