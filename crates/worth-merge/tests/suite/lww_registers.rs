//! Last-writer-wins registers: one-sided writes stand, two writes keep the
//! later logical write, and the merge is a commutative, associative,
//! idempotent function of canonical content.
use proptest::prelude::*;
use worth_merge::{reconcile_lww, LwwWrite, Winner};

fn write(stamp: u64, rank: u64, value: &[u8]) -> LwwWrite {
    LwwWrite {
        stamp,
        rank,
        value: value.to_vec(),
    }
}

/// The write a merge keeps.
fn merged(base: &LwwWrite, target: &LwwWrite, source: &LwwWrite) -> LwwWrite {
    match reconcile_lww(base, target, source) {
        Winner::Target => target.clone(),
        Winner::Source => source.clone(),
    }
}

#[test]
fn a_one_sided_write_stands_whatever_its_stamp() {
    let base = write(9, 0, b"old");
    let older_rewrite = write(3, 0, b"new");
    assert_eq!(reconcile_lww(&base, &base, &older_rewrite), Winner::Source);
    assert_eq!(reconcile_lww(&base, &older_rewrite, &base), Winner::Target);
}

#[test]
fn two_writes_keep_the_later_stamp_then_rank_then_bytes() {
    let base = write(1, 0, b"base");
    assert_eq!(
        merged(&base, &write(5, 9, b"a"), &write(6, 0, b"b")).value,
        b"b"
    );
    assert_eq!(
        merged(&base, &write(6, 2, b"a"), &write(6, 1, b"b")).value,
        b"a"
    );
    assert_eq!(
        merged(&base, &write(6, 1, b"ab"), &write(6, 1, b"a")).value,
        b"ab"
    );
    assert_eq!(
        merged(&base, &write(6, 1, b"a"), &write(6, 1, b"b")).value,
        b"b"
    );
}

#[test]
fn identical_writes_on_both_sides_converge() {
    let base = write(1, 0, b"base");
    let same = write(4, 2, b"v");
    assert_eq!(merged(&base, &same, &same.clone()), same);
}

fn small_write() -> impl Strategy<Value = LwwWrite> {
    (0u64..3, 0u64..3, prop::collection::vec(0u8..3, 0..3))
        .prop_map(|(stamp, rank, value)| LwwWrite { stamp, rank, value })
}

proptest! {
    #[test]
    fn exchanging_sides_keeps_the_same_write(
        base in small_write(), a in small_write(), b in small_write(),
    ) {
        prop_assert_eq!(merged(&base, &a, &b), merged(&base, &b, &a));
    }

    #[test]
    fn three_branches_fold_to_one_write_in_either_grouping(
        base in small_write(), a in small_write(), b in small_write(), c in small_write(),
    ) {
        let left = merged(&base, &merged(&base, &a, &b), &c);
        let right = merged(&base, &a, &merged(&base, &b, &c));
        prop_assert_eq!(left, right);
    }

    #[test]
    fn merging_a_write_with_itself_keeps_it(base in small_write(), a in small_write()) {
        prop_assert_eq!(merged(&base, &a, &a.clone()), a);
    }

    #[test]
    fn the_kept_write_is_never_older_than_a_changed_side(
        base in small_write(), a in small_write(), b in small_write(),
    ) {
        let kept = merged(&base, &a, &b);
        let key = |w: &LwwWrite| (w.stamp, w.rank, w.value.clone());
        if a != base && b != base {
            prop_assert!(key(&kept) >= key(&a) && key(&kept) >= key(&b));
        }
    }
}
