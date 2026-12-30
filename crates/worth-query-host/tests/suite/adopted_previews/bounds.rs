//! A preview nobody lands costs a bounded amount of memory and nothing
//! durable, and takes nothing from the readings of published commits.

use crate::suite::fixture::TurnedDown;
use crate::suite::one_job::DemandOnce;
use worth_query_host::{Demanded, MemoBudget, MemoSweepLimits};

use super::*;

fn abandon(w: &World, side: i64) {
    let who = w.maker.principal();
    let shown = w.maker.preview_act::<Cut, _, _>(
        who,
        None,
        |d| d.set(w.ids[0], Blank::SIDE, side),
        |_, head| w.ran.previewed(head, &w.ids),
    );
    assert_eq!(shown.unwrap(), side * side + 4 + 9);
}

#[test]
fn abandoned_previews_write_nothing_and_disturb_no_published_reading() {
    let w = World::new();
    assert_eq!(w.read(), (14, vec![0, 1, 2, TOTAL]));
    let diagnostics = w.home.diagnostics();
    let (stats, writes) = (w.home.memo_stats().unwrap(), w.home.media_counters().writes);
    let mut staged = Vec::new();
    for side in 10..30 {
        abandon(&w, side);
        assert_eq!(w.ran.take(), [0, TOTAL]);
        staged.push(diagnostics.reading_stats().staged);
    }
    // Each keeps the two answers it computed; only the last few are kept.
    assert_eq!(staged[..8], [2, 4, 6, 8, 10, 12, 14, 16]);
    assert!(staged[8..].iter().all(|&kept| kept == 16));
    assert_eq!(w.home.media_counters().writes, writes);
    assert_eq!(w.home.memo_stats().unwrap(), stats);
    assert_eq!(w.read(), (14, vec![]));

    w.home.storage().reclaim_pages().unwrap();
    assert_eq!(diagnostics.reading_stats().staged, 0);
    drop(diagnostics);
    let sweep = MemoSweepLimits::new(1024, 1024);
    let swept = w.home.storage().retire_memos_within_budget(sweep).unwrap();
    assert_eq!((swept.rows_examined, swept.rows_retired), (4, 0));
    let ran = Ran::default();
    let (home, maker, ids) = w.reopened::<Mill>();
    let total = ran.persisted::<_, Area>(&home, &maker.pin().unwrap(), &ids);
    assert_eq!((total, ran.take()), (14, vec![]));
}

#[test]
fn kept_previews_share_the_resident_budget_and_leave_it_in_order_of_use() {
    let budget = MemoBudget::entries(6.try_into().unwrap());
    let w = World::with(config().memo_budget(budget));
    let used = || {
        let stats = w.home.diagnostics().reading_stats();
        assert!(w.home.memo_stats().unwrap().resident + stats.staged <= 6);
        stats.staged
    };
    assert_eq!(w.read(), (14, vec![0, 1, 2, TOTAL]));
    abandon(&w, 10);
    assert_eq!((used(), w.ran.take()), (2, vec![0, TOTAL]));
    assert_eq!(w.read(), (14, vec![]));
    // The three areas were used before the preview, and the total after it.
    let row = [w.ids[2].id()];
    let pin = w.maker.pin().unwrap();
    let kept = [b"p", b"q", b"r", b"s"].map(|recipe| {
        pin.ask_once::<Area>(Reading::for_rows(recipe, &row), |r, _| {
            Ok(w.ran.area(r, (2, w.ids[2]))?)
        })
        .unwrap();
        used()
    });
    assert_eq!((kept, w.ran.take()), ([2, 2, 2, 0], vec![2; 4]));
    assert_eq!(w.read(), (14, vec![]));
}

#[test]
fn a_refused_typed_parent_leaves_none_of_its_children_to_the_landing() {
    for refuses in [true, false] {
        let w = World::new();
        w.set(w.work, 0, 10);
        let review = w.maker.branches().review(w.work).unwrap();
        let shown = review.with_candidate(|head| {
            let total = head.demand::<Appraise>(of_total(w.ids[0]), |r, _| {
                let total = w.ran.total::<_, Area>(r, &w.ids).unwrap();
                match refuses {
                    true => Err(Demanded::Refused(TurnedDown::Because { code: 1 })),
                    false => Ok(total),
                }
            });
            Ok(matches!(
                total,
                Err(Demanded::Refused(TurnedDown::Because { code: 1 }))
            ))
        });
        assert_eq!(shown.unwrap(), refuses);
        w.ran.take();
        w.merge();
        let ran = if refuses {
            vec![0, 1, 2, TOTAL]
        } else {
            vec![]
        };
        let total = appraised(&w.ran, &w.home, &w.maker.pin().unwrap(), &w.ids);
        assert_eq!((total, w.ran.take()), (113, ran));
    }
}

#[test]
fn preview_retention_can_be_reduced_or_disabled() {
    for limit in [0, 1] {
        let w = World::with(config().memo_budget(MemoBudget::default().previews(limit)));
        w.read();
        for side in [10, 11] {
            abandon(&w, side);
            assert_eq!(w.home.diagnostics().reading_stats().staged, 2 * limit);
        }
    }
}
