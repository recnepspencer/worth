//! A criss-cross merge decides a lawful aspect against each best common
//! ancestor, one holding the aspect and one predating it: the bases agree
//! when the law lands one answer against both (equal counts are two equal
//! creations against the base lacking the counter), and a law that would
//! land another answer against one of them refuses rather than keep a side.

use worth_home::{ForkNote, Home, MergeOptions, ReplayActor};
use worth_id::{BranchId, EntityId, SchemaAspectId};
use worth_relational::{ConflictKind, DurabilityPolicy, Error, Resolutions, MAIN};
use worth_value::Value;

use super::fixture::unbounded_work;
use super::fixture::{NODE, SCOPE};
use super::law_parity::{home, ints, put, COUNT, FILLER, TAGS};

fn held(home: &Home, branch: BranchId, node: EntityId, law: SchemaAspectId) -> Option<Vec<Value>> {
    home.begin(branch, None).unwrap().get(node, law).unwrap()
}

/// A node without `law`; `right` forks, `MAIN` writes `law` as `first`
/// (L1) and `right` moves on elsewhere (R1), then each merges the other's
/// commit, so their best common ancestors are L1, holding `first`, and R1,
/// without it. Answers `right` and the node.
fn criss_cross(home: &Home, law: SchemaAspectId, first: &[i64]) -> (BranchId, EntityId) {
    let node = home.act(MAIN, |tx| tx.create(NODE, 0, SCOPE)).unwrap().0;
    let right = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    put(home, MAIN, node, law, ints(first));
    let left_one = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    put(home, right, node, FILLER, ints(&[1]));
    let merge = MergeOptions::default();
    home.merge_branch(MAIN, right, &merge, None).unwrap();
    home.merge_branch(right, left_one, &merge, None).unwrap();
    (right, node)
}

#[test]
fn equal_counts_over_bases_that_differ_on_the_counter_refuse_on_disagreement() {
    // Against L1 both sides add 3 to 5, overflowing the range at 11; only
    // against R1 are the 8s two equal creations.
    let home = home();
    let (right, node) = criss_cross(&home, COUNT, &[5]);
    put(&home, MAIN, node, COUNT, ints(&[8]));
    put(&home, right, node, COUNT, ints(&[8]));
    let preview = home
        .preview_merge(MAIN, right, &Resolutions::new(), &unbounded_work())
        .unwrap();
    let kinds: Vec<_> = (preview.conflicts.iter())
        .filter(|conflict| conflict.aspect() == COUNT)
        .map(|conflict| conflict.kind())
        .collect();
    assert_eq!(kinds, [ConflictKind::BasesDisagree]);
    let refused = home.merge_branch(MAIN, right, &MergeOptions::default(), None);
    assert!(
        matches!(refused, Err(Error::MergeConflicts { conflicts: 1 })),
        "{refused:?}"
    );
    assert_eq!(held(&home, MAIN, node, COUNT), Some(ints(&[8])));
}

#[test]
fn a_counter_neither_side_moved_merges_over_bases_that_differ_on_it() {
    // Against L1 both sides kept 5; against R1 they are two equal
    // creations of 5: the bases agree.
    let home = home();
    let (right, node) = criss_cross(&home, COUNT, &[5]);
    home.merge_branch(MAIN, right, &MergeOptions::default(), None)
        .unwrap();
    assert_eq!(held(&home, MAIN, node, COUNT), Some(ints(&[5])));
}

#[test]
fn an_additive_set_one_side_kept_merges_to_the_other_across_a_criss_cross() {
    // One side adds 2 to L1's {1} and the other keeps it: against L1 the
    // adder wins outright, and against R1 the union is the adder's set.
    for adder_is_target in [true, false] {
        let home = home();
        let (right, node) = criss_cross(&home, TAGS, &[1]);
        let adder = if adder_is_target { MAIN } else { right };
        put(&home, adder, node, TAGS, ints(&[1, 2]));
        home.merge_branch(MAIN, right, &MergeOptions::default(), None)
            .unwrap_or_else(|refused| panic!("adder is target {adder_is_target}: {refused:?}"));
        assert_eq!(held(&home, MAIN, node, TAGS), Some(ints(&[1, 2])));
    }
}

#[test]
fn a_picked_increment_agrees_with_the_base_predating_the_counter() {
    let home = home();
    let (right, node) = criss_cross(&home, COUNT, &[5]);
    put(&home, right, node, COUNT, ints(&[8]));
    let change = home.branch(right).unwrap().head();
    home.cherry_pick(MAIN, change, ReplayActor::System, None)
        .unwrap();
    // The two 8s are equal creations against R1 and one +3 against L1.
    let preview = home
        .preview_merge(MAIN, right, &Resolutions::new(), &unbounded_work())
        .unwrap();
    assert!(preview.conflicts.is_empty(), "{preview:?}");
    home.merge_branch(MAIN, right, &MergeOptions::default(), None)
        .unwrap();
    assert_eq!(held(&home, MAIN, node, COUNT), Some(ints(&[8])));
}
