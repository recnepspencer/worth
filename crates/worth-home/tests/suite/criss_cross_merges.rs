//! A merge with several best common ancestors decides each row against
//! every one of them: rows the bases agree on merge as usual, and a row on
//! which they disagree is a conflict, never a silent pick of one base.

use worth_home::{ForkNote, Home, MergeOptions};
use worth_id::{BranchId, EntityId};
use worth_relational::{ConflictKind, DurabilityPolicy, Error, Resolutions, MAIN};
use worth_value::Value;

use super::fixture::unbounded_work;
use super::fixture::{home, labelled, text, LABEL};

fn set(home: &Home, branch: BranchId, node: EntityId, name: &str, rank: i64) {
    home.act(branch, |tx| {
        tx.put(node, LABEL, vec![text(name), Value::Int(rank)])
    })
    .unwrap();
}

fn rank(home: &Home, branch: BranchId, node: EntityId) -> Option<Value> {
    let fields = home.begin(branch, None).unwrap().get(node, LABEL).unwrap();
    fields.map(|fields| fields[1].clone())
}

/// From `x`, `y` and `z` at 0, `left` sets `x` to 1 (L1) and `right` sets
/// `y` to 1 (R1), then each merges the other's commit: L2 = L1 + R1 and
/// R2 = R1 + L1, whose best common ancestors are both L1 and R1. Answers
/// `right` and the three nodes.
fn criss_cross(home: &Home) -> (BranchId, [EntityId; 3]) {
    let [x, y, z] = ["x", "y", "z"].map(|name| labelled(home, name, 0));
    let right = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    set(home, MAIN, x, "x", 1);
    let left_one = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    set(home, right, y, "y", 1);
    let merge = MergeOptions::default();
    home.merge_branch(MAIN, right, &merge, None).unwrap();
    home.merge_branch(right, left_one, &merge, None).unwrap();
    (right, [x, y, z])
}

#[test]
fn a_criss_cross_merge_never_reverts_a_later_change_to_a_merged_row() {
    // `left` reverts `x` and merges `right`, then `right` reverts `y` and
    // merges `left`: whichever base a merge preferred, one of them would
    // undo the revert.
    for reverting_left in [true, false] {
        let home = home();
        let (right, [x, y, _]) = criss_cross(&home);
        let (target, source, node, name) = if reverting_left {
            (MAIN, right, x, "x")
        } else {
            (right, MAIN, y, "y")
        };
        set(&home, target, node, name, 0);
        let preview = home
            .preview_merge(target, source, &Resolutions::new(), &unbounded_work())
            .unwrap();
        assert_eq!(preview.conflicts.len(), 1, "left reverts: {reverting_left}");
        assert_eq!(preview.conflicts[0].kind(), ConflictKind::BasesDisagree);
        assert_eq!(preview.conflicts[0].entity(), node);
        let refused = home.merge_branch(target, source, &MergeOptions::default(), None);
        assert!(
            matches!(refused, Err(Error::MergeConflicts { conflicts: 1 })),
            "{refused:?}"
        );
        assert_eq!(rank(&home, target, node), Some(Value::Int(0)));
        use super::fixture::{principal, SCOPE};
        use super::governed::grant;
        use worth_authz::{Ability, GrantTarget};
        use worth_relational::{MergeDecision, Side};
        grant(&home, 1, &[Ability::Read], GrantTarget::Scope(SCOPE));
        grant(
            &home,
            1,
            &[Ability::Read, Ability::Enter],
            GrantTarget::Branch(target),
        );
        let mut options = MergeOptions::default();
        options
            .resolutions
            .choose(&preview.conflicts[0], Side::Source);
        home.merge_branch(target, source, &options, None).unwrap();
        let pin = home.view(target, principal(1), None).unwrap();
        assert_eq!(
            pin.why_merged(node, LABEL).unwrap().unwrap().decision,
            MergeDecision::ManualResolution
        );
    }
}

#[test]
fn a_row_every_base_agrees_on_merges_across_a_criss_cross() {
    let home = home();
    let (right, [x, y, z]) = criss_cross(&home);
    set(&home, right, z, "z", 2);
    home.merge_branch(MAIN, right, &MergeOptions::default(), None)
        .unwrap();
    for (node, rank_now) in [(x, 1), (y, 1), (z, 2)] {
        assert_eq!(rank(&home, MAIN, node), Some(Value::Int(rank_now)));
    }
}
