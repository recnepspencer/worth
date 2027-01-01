//! A preview nobody lands costs a bounded amount of memory and nothing
//! durable, and takes nothing from the readings of published commits.

use worth_query_open::MemoBudget;
use worth_query_ops::MemoSweepLimits;

use super::*;

fn abandon(w: &World, side: i64) {
    let shown = w
        .maker
        .with(Cut {
            ops: worth_query_decl::BoundedVec::new(vec![CutOp::SetBlankSide {
                blank: w.ids[0],
                side,
            }])
            .unwrap(),
        })
        .and_then(|staged| staged.into_inspected(|_, head| previewed(head, &w.ids)));
    assert_eq!(shown.unwrap(), side * side + 4 + 9);
}

#[test]
fn abandoned_previews_write_nothing_and_disturb_no_published_reading() {
    let w = World::new();
    assert_eq!(w.read(), (14, vec![0, 1, 2, TOTAL]));
    let diagnostics = worth_query_ops::OpsHome::new(&w.home).diagnostics();
    let (stats, writes) = (
        worth_query_ops::OpsHome::new(&w.home).memo_stats().unwrap(),
        worth_query_ops::OpsHome::new(&w.home)
            .media_counters()
            .writes,
    );
    let mut staged = Vec::new();
    for side in 10..30 {
        abandon(&w, side);
        assert_eq!(w.ran.take(), [0, TOTAL]);
        staged.push(diagnostics.reading_stats().staged);
    }
    // Each keeps the two answers it computed; only the last few are kept.
    assert_eq!(staged[..8], [2, 4, 6, 8, 10, 12, 14, 16]);
    assert!(staged[8..].iter().all(|&kept| kept == 16));
    assert_eq!(
        worth_query_ops::OpsHome::new(&w.home)
            .media_counters()
            .writes,
        writes
    );
    assert_eq!(
        worth_query_ops::OpsHome::new(&w.home).memo_stats().unwrap(),
        stats
    );
    assert_eq!(w.read(), (14, vec![]));

    worth_query_ops::OpsHome::new(&w.home)
        .reclaim_pages()
        .unwrap();
    assert_eq!(diagnostics.reading_stats().staged, 0);
    drop(diagnostics);
    let sweep = MemoSweepLimits::new(1024, 1024);
    let swept = worth_query_ops::OpsHome::new(&w.home)
        .retire_memos_within_budget(sweep)
        .unwrap();
    assert_eq!((swept.rows_examined, swept.rows_retired), (4, 0));
    assert_eq!(w.reopened::<Mill>().read(), (14, vec![]));
}

#[test]
fn kept_previews_share_the_resident_budget_and_leave_it_in_order_of_use() {
    let budget = MemoBudget::entries(6.try_into().unwrap());
    let w = World::with(config().memo_budget(budget));
    let used = || {
        let stats = worth_query_ops::OpsHome::new(&w.home)
            .diagnostics()
            .reading_stats();
        assert!(
            worth_query_ops::OpsHome::new(&w.home)
                .memo_stats()
                .unwrap()
                .resident
                + stats.staged
                <= 6
        );
        stats.staged
    };
    assert_eq!(w.read(), (14, vec![0, 1, 2, TOTAL]));
    abandon(&w, 10);
    assert_eq!((used(), w.ran.take()), (2, vec![0, TOTAL]));
    assert_eq!(w.read(), (14, vec![]));
    // The three areas were used before the preview, and the total after it.
    let pin = w.maker.pin().unwrap();
    let kept = [1, 2, 3, 4].map(|number| {
        pin.once::<Plain>(Plainly::Area(w.ids[2], number)).unwrap();
        used()
    });
    assert_eq!((kept, w.ran.take()), ([2, 2, 2, 0], vec![2; 4]));
    assert_eq!(w.read(), (14, vec![]));
}

#[test]
fn a_declined_answer_is_adopted_with_every_answer_it_was_given() {
    for declined in [true, false] {
        let w = World::new();
        w.set(w.work, 0, 10);
        let asked = Appraising {
            blanks: w.ids.clone(),
            declined,
        };
        let expected = match declined {
            true => Reply::Declined(TurnedDown::Because { code: 1 }),
            false => Reply::Answered(113),
        };
        let review = w
            .maker
            .branches()
            .review(worth_query_host::ReviewTarget::Merge(w.work))
            .unwrap();
        let shown = review.with_candidate(|head| head.demand::<Appraise>(&asked));
        assert_eq!(shown.unwrap(), expected);
        assert_eq!(w.ran.take(), [0, 1, 2, TOTAL]);
        w.merge();
        let landed = w.home.persist::<Appraise>(&w.maker.pin().unwrap(), &asked);
        assert_eq!((landed.unwrap(), w.ran.take()), (expected, vec![]));
        assert_eq!(w.read(), (113, vec![TOTAL]));
    }
}

#[test]
fn preview_retention_can_be_reduced_or_disabled() {
    for limit in [0, 1] {
        let w = World::with(config().memo_budget(MemoBudget::default().previews(limit)));
        w.read();
        for side in [10, 11] {
            abandon(&w, side);
            assert_eq!(
                worth_query_ops::OpsHome::new(&w.home)
                    .diagnostics()
                    .reading_stats()
                    .staged,
                2 * limit
            );
        }
    }
}
