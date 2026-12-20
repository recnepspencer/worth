//! A merge that moves an entity to another partition moves its unique
//! claims with it: the value is claimed in the partition it enters, so it
//! cannot duplicate a value held there, and released in the partition it
//! leaves, so no claim is left behind there.

use worth_home::{ForkNote, Home, MergeOptions};
use worth_id::{BranchId, EntityId, ScopeKey};
use worth_relational::{DurabilityPolicy, Error, MAIN};
use worth_value::GraphBreach;
use worth_value::Value;

use super::fixture::{home, labelled, text, LABEL, NODE, SCOPE};

/// The partition the entity moves into.
const ENTERED: ScopeKey = ScopeKey::__from_raw_storage(2);

/// Creates a node labelled `[name, rank]` in `scope` on `branch`.
fn create(
    home: &Home,
    branch: BranchId,
    scope: ScopeKey,
    name: &str,
    rank: i64,
) -> Result<EntityId, Error> {
    home.act(branch, |tx| {
        let node = tx.create(NODE, 0, scope)?;
        tx.put(node, LABEL, vec![text(name), Value::Int(rank)])?;
        Ok(node)
    })
    .map(|(node, _)| node)
}

/// Forks `MAIN` and, on the fork, moves `node` into `ENTERED` labelled
/// `[name, 1]`.
fn moved_on_fork(home: &Home, node: EntityId, name: &str) -> BranchId {
    let fork = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    home.act(fork, |tx| {
        tx.delete(node)?;
        tx.insert(node, 0, ENTERED)?;
        tx.put(node, LABEL, vec![text(name), Value::Int(1)])
    })
    .unwrap();
    fork
}

fn is_uniqueness(outcome: &Result<impl std::fmt::Debug, Error>) -> bool {
    matches!(
        outcome,
        Err(Error::Law {
            law: GraphBreach::Uniqueness,
            ..
        })
    )
}

#[test]
fn a_merge_cannot_move_a_value_into_a_partition_that_holds_it() {
    let home = home();
    let node = labelled(&home, "alpha", 1);
    let fork = moved_on_fork(&home, node, "alpha");
    create(&home, MAIN, ENTERED, "alpha", 1).unwrap();
    let refused = home.merge_branch(MAIN, fork, &MergeOptions::default(), None);
    assert!(is_uniqueness(&refused), "{refused:?}");
    let placed = home.begin(MAIN, None).unwrap().get(node, LABEL).unwrap();
    assert_eq!(placed, Some(vec![text("alpha"), Value::Int(1)]));
}

#[test]
fn a_moved_value_is_claimed_where_it_lands_and_freed_where_it_left() {
    let home = home();
    let node = labelled(&home, "alpha", 1);
    let fork = moved_on_fork(&home, node, "alpha");
    labelled(&home, "unrelated", 1);
    home.merge_branch(MAIN, fork, &MergeOptions::default(), None)
        .unwrap();
    let taken = create(&home, MAIN, ENTERED, "alpha", 2);
    assert!(is_uniqueness(&taken), "the moved node holds it: {taken:?}");
    create(&home, MAIN, SCOPE, "alpha", 2).expect("free where the node left");
}

#[test]
fn a_move_that_also_renames_leaves_no_claim_where_it_left() {
    let home = home();
    let node = labelled(&home, "alpha", 1);
    let fork = moved_on_fork(&home, node, "beta");
    labelled(&home, "unrelated", 1);
    home.merge_branch(MAIN, fork, &MergeOptions::default(), None)
        .unwrap();
    create(&home, MAIN, SCOPE, "alpha", 2).expect("no ghost claim of \"alpha\"");
    let taken = create(&home, MAIN, ENTERED, "beta", 2);
    assert!(is_uniqueness(&taken), "the moved node holds it: {taken:?}");
}
