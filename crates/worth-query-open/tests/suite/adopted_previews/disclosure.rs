//! S8: an answer is adopted only under the very disclosure it was computed
//! under. Who else previewed, and what a hidden row held, shows in neither
//! the answer nor whether a producer ran.

use worth_query_decl::{EntityId, Rights};
use worth_query_host::{Grant, GrantTarget};

use super::super::fixture::grant;
use super::*;

/// Withholds `row` from `reader` on every branch.
pub(super) fn withhold(home: &Home<Mill>, reader: EntityId, row: Id) {
    let withheld = Grant::deny(
        worth_query_host::grant_named(b"withheld blank"),
        reader,
        Rights::of(&[Ability::Read]),
        GrantTarget::Entity(row.id()),
    );
    home.govern(|tx| tx.grant(&withheld)).unwrap();
}

/// What a supplier who may not see blank 1 learns from its own preview and
/// from the landed head, where that blank has `hidden` for a side and the
/// maker, who sees everything, `inspected` the same merge before.
fn supplier_sees(hidden: i64, inspected: bool) -> [(i64, Vec<usize>); 3] {
    let w = World::new();
    let supplier = principal(&w.home, "supplier", OWNER);
    grant(
        &w.home,
        ("work", supplier),
        OWNER,
        GrantTarget::Branch(w.work),
    );
    withhold(&w.home, supplier, w.ids[1]);
    let supplier = w.home.session(supplier).unwrap();
    w.set(w.work, 0, 10);
    w.set(w.work, 1, hidden);
    if inspected {
        assert_eq!(w.review().0, 100 + hidden * hidden + 9);
    }
    let read = || {
        let total = Mill::saved(&w.home, &supplier.pin().unwrap(), &w.ids);
        (total, w.ran.take())
    };
    let before = read();
    let review = supplier
        .branches()
        .review(worth_query_host::ReviewTarget::Merge(w.work))
        .unwrap();
    let shown = review.with_candidate(|head| previewed(head, &w.ids));
    let shown = (shown.unwrap(), w.ran.take());
    w.merge();
    if inspected {
        assert_eq!(w.read(), (100 + hidden * hidden + 9, vec![]));
    }
    [before, shown, read()]
}

#[test]
fn a_supplier_learns_nothing_from_a_hidden_row_or_anothers_preview() {
    let twin = supplier_sees(20, false);
    assert_eq!(
        twin,
        [
            (1 + 9, vec![0, 1, 2, TOTAL]),
            (100 + 9, vec![0, TOTAL]),
            (100 + 9, vec![]),
        ],
        "the withheld blank counts for nothing, and its change reaches nothing"
    );
    for (hidden, inspected) in [(20, true), (77, false), (77, true)] {
        assert_eq!(supplier_sees(hidden, inspected), twin);
    }
}

#[test]
fn rights_withdrawn_after_the_preview_leave_its_answers_unused() {
    let w = World::new();
    w.set(w.work, 1, 20);
    assert_eq!(w.review().0, 1 + 400 + 9);
    w.merge();
    withhold(&w.home, w.maker.principal(), w.ids[1]);
    assert_eq!(w.read(), (1 + 9, vec![0, 1, 2, TOTAL]));
}

#[test]
fn a_preview_withheld_at_its_release_keeps_nothing() {
    let w = World::new();
    w.set(w.work, 0, 10);
    let review = w
        .maker
        .branches()
        .review(worth_query_host::ReviewTarget::Merge(w.work))
        .unwrap();
    let pin = w.maker.pin().unwrap();
    let sample = || {
        worth_query_ops::OpsHome::new(&w.home)
            .diagnostics()
            .question_stats::<Total>(&pin, None)
            .unwrap()
    };
    let start = sample();
    let withheld = review.with_candidate(|head| {
        let total = previewed(head, &w.ids)?;
        w.set(MAIN, 2, 30);
        Ok(total)
    });
    assert!(matches!(withheld, Err(ref e) if e.code() == "HOST_RELEASE_UNAVAILABLE"));
    let attempts = sample()
        .since(start)
        .unwrap()
        .settlement
        .attempts
        .merge_preview;
    assert_eq!((attempts.executions, attempts.discarded), (1, 1));
    assert_eq!(
        worth_query_ops::OpsHome::new(&w.home)
            .diagnostics()
            .reading_stats()
            .staged,
        0
    );
    w.ran.take();
    w.merge();
    assert_eq!(w.read(), (100 + 4 + 900, vec![0, 1, 2, TOTAL]));
}
