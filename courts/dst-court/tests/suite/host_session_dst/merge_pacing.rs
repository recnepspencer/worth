//! A merge can restore a visible size and restamp an unrelated filing.
//! Only a filing Alice can see should interrupt the page's debounce.

use super::{observe, run, simulate, Answer, Op, Plan, Tally, Trace, World};

#[test]
fn merging_hidden_filings_with_a_visible_edit_preserves_twin_observations() {
    simulate(
        1_565_402_327_135_033_612,
        80,
        &mut Trace::default(),
        &mut Tally::default(),
    );
}

#[test]
fn a_hidden_filing_keeps_the_size_edit_paced_across_a_merge_and_reopen() {
    for settle in [Op::Advance { micros: 2_000_000 }, Op::Crash] {
        mixed_merge(
            Op::Insert {
                folder: 1,
                size: 111,
                cost: 1,
            },
            settle,
            false,
        );
    }
}

#[test]
fn a_visible_filing_interrupts_debounce_even_when_membership_is_unchanged() {
    // An existing filing restamped on main, then a new one from the feature.
    for filing in [
        Op::Insert {
            folder: 0,
            size: 111,
            cost: 1,
        },
        Op::ForkWrite {
            folder: 0,
            size: 111,
        },
    ] {
        mixed_merge(filing, Op::Advance { micros: 2_000_000 }, true);
    }
}

fn mixed_merge(filing: Op, settle: Op, visible: bool) {
    let mut twins = vec![World::create(), World::create()];
    let mut plan = Plan::default();
    let mut last = None;
    let mut step = |op: Op| {
        let answers = run(&mut twins, &plan, &op);
        assert!(
            matches!(
                answers[0],
                Answer::Done | Answer::Doc(_) | Answer::Forked { .. }
            ),
            "{op}: {answers:?}"
        );
        assert!(answers[0].alike(&answers[1]));
        plan.absorb(&op, &answers, 1_000_000);
        if matches!(op, Op::Crash) {
            last = None;
        }
        observe::observe(&mut twins[0], (&plan, 0), (&op, &mut last)).expect("fresh pages")
    };
    step(Op::Insert {
        folder: 0,
        size: 304,
        cost: 1,
    });
    step(Op::Edit { doc: 0, size: 109 });
    step(Op::Fork);
    step(Op::Revert);
    let already_visible = visible && matches!(filing, Op::Insert { .. });
    step(filing);
    let before = step(settle);
    assert_eq!(
        before.docs,
        [
            (true, 109),
            (already_visible, if already_visible { 111 } else { -1 })
        ]
    );
    let merged = step(Op::Merge);
    assert!(merged.posture_moved && merged.immediate);
    assert_eq!(
        merged.docs,
        [(true, 304), (visible, if visible { 111 } else { -1 })]
    );
    assert_eq!(merged.debounce, visible);
    assert!(!step(Op::Advance { micros: 1_999_999 }).debounce);
    // The lens checks every delivered frame against the fresh page.
    assert_eq!(step(Op::Advance { micros: 1 }).debounce, !visible);
}
