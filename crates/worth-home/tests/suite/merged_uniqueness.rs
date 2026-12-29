//! A merge keeps every unique declaration over the rows it lands: claims
//! follow the merged values, whichever side a conflict resolves to, so no
//! two entities share a unique value and no claim outlives its value.

use worth_home::{ForkNote, Home, MergeOptions};
use worth_id::{BranchId, EntityId};
use worth_relational::{DurabilityPolicy, Error, Resolutions, Side, MAIN};
use worth_value::GraphBreach;
use worth_value::Value;

use super::fixture::unbounded_work;
use super::fixture::{home, label, labelled, text, LABEL, NODE, SCOPE};

fn rename(home: &Home, branch: BranchId, node: EntityId, name: &str, rank: i64) {
    home.act(branch, |tx| {
        tx.put(node, LABEL, vec![text(name), Value::Int(rank)])
    })
    .unwrap();
}

/// `E = ["alpha", 1]` on the base, `["alpha", 2]` on `MAIN` and
/// `["beta", 3]` on the fork, so the rank conflicts field by field;
/// answers the fork and `E`.
fn renamed_apart(home: &Home) -> (BranchId, EntityId) {
    let node = labelled(home, "alpha", 1);
    let fork = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    rename(home, MAIN, node, "alpha", 2);
    rename(home, fork, node, "beta", 3);
    (fork, node)
}

/// The merge of the fork into `MAIN` with its one conflict resolved to the
/// target.
fn keeping_target(home: &Home, fork: BranchId) -> MergeOptions<'static> {
    let preview = home
        .preview_merge(MAIN, fork, &Resolutions::new(), &unbounded_work())
        .unwrap();
    assert_eq!(preview.conflicts.len(), 1);
    let mut resolutions = Resolutions::new();
    resolutions.choose(&preview.conflicts[0], Side::Target);
    MergeOptions {
        resolutions,
        ..MergeOptions::default()
    }
}

#[test]
fn a_resolved_merge_cannot_land_a_value_the_target_side_still_holds() {
    let home = home();
    let (fork, node) = renamed_apart(&home);
    let other = home.act(fork, |tx| Ok(label(tx, "alpha", 99))).unwrap().0;
    let options = keeping_target(&home, fork);
    let refused = home.merge_branch(MAIN, fork, &options, None);
    assert!(
        matches!(
            refused,
            Err(Error::Law {
                law: GraphBreach::Uniqueness,
                ..
            })
        ),
        "E keeps \"alpha\" on the target, so F cannot take it: {refused:?}"
    );
    let mut tx = home.begin(MAIN, None).unwrap();
    assert!(!tx.exists(other).unwrap());
    assert_eq!(
        tx.get(node, LABEL).unwrap(),
        Some(vec![text("alpha"), Value::Int(2)])
    );
}

#[test]
fn a_value_the_resolution_discards_leaves_no_claim_behind() {
    let home = home();
    let (fork, node) = renamed_apart(&home);
    let options = keeping_target(&home, fork);
    home.merge_branch(MAIN, fork, &options, None).unwrap();
    let mut tx = home.begin(MAIN, None).unwrap();
    assert_eq!(
        tx.get(node, LABEL).unwrap(),
        Some(vec![text("alpha"), Value::Int(2)])
    );
    label(&mut tx, "beta", 1);
    assert!(
        home.commit(tx).is_committed(),
        "\"beta\" is free again on the target"
    );
    let taken = home.act(MAIN, |tx| {
        let node = tx.create(NODE, 0, SCOPE)?;
        tx.put(node, LABEL, vec![text("alpha"), Value::Int(3)])
    });
    assert!(
        matches!(
            taken,
            Err(Error::Law {
                law: GraphBreach::Uniqueness,
                ..
            })
        ),
        "E still holds \"alpha\": {taken:?}"
    );
}
