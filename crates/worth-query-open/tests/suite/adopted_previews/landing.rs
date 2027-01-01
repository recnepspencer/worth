//! Landing what a preview showed runs nothing the preview ran, through every
//! door that lands one, and leaves the same answers and causes on disk as
//! computing them on the landed commit.

use super::super::fixture::grant;
use super::*;
use worth_query_host::GrantTarget;
use worth_query_ops::PinnedSnapshotOpsExt;

/// A way to show an unpublished head, then to land what it showed. Answers
/// the total the preview showed, and what ran for it.
type Land = fn(&World) -> (i64, Vec<usize>);

fn fast_forwarded(w: &World) -> (i64, Vec<usize>) {
    w.set(w.work, 0, 10);
    w.set(w.work, 1, 20);
    let shown = w.review();
    w.merge();
    shown
}

fn picked(w: &World) -> (i64, Vec<usize>) {
    w.set(MAIN, 1, 20);
    w.set(w.work, 0, 10);
    let branches = w.maker.branches();
    branches.switch(w.work).unwrap();
    let selected = w.maker.pin().unwrap().commit();
    branches.switch(MAIN).unwrap();
    let shown = branches
        .review(worth_query_host::ReviewTarget::CherryPick(selected))
        .unwrap();
    let total = shown
        .with_candidate(|head| {
            assert_eq!(
                head.query_with(Sided { side: 10 }, worth_query_host::QueryOptions::All)?
                    .into_rows()
                    .len(),
                1
            );
            previewed(head, &w.ids)
        })
        .unwrap();
    assert_eq!(total, 100 + 400 + 9);
    let ran = w.ran.take();
    assert!(matches!(
        shown.commit(None, None).unwrap(),
        worth_query_host::LandingOutcome::Landed { .. }
    ));
    (total, ran)
}

fn reverted(w: &World) -> (i64, Vec<usize>) {
    for (at, side) in [(0, 10), (1, 20)] {
        w.set(MAIN, at, side);
    }
    w.set(MAIN, 2, 30);
    let selected = w.maker.pin().unwrap().commit();
    let branches = w.maker.branches();
    let review = branches
        .review(worth_query_host::ReviewTarget::Revert(selected))
        .unwrap();
    let total = review
        .with_candidate(|head| previewed(head, &w.ids))
        .unwrap();
    let ran = w.ran.take();
    assert!(matches!(
        review.commit(None, None).unwrap(),
        worth_query_host::LandingOutcome::Landed { .. }
    ));
    (total, ran)
}

fn published(w: &World) -> (i64, Vec<usize>) {
    let (total, staged) = w
        .maker
        .prepare_preview(
            &w.maker
                .plan(Cut {
                    ops: worth_query_decl::BoundedVec::new(vec![
                        CutOp::SetBlankSide {
                            blank: w.ids[0],
                            side: 10,
                        },
                        CutOp::SetBlankSide {
                            blank: w.ids[1],
                            side: 20,
                        },
                    ])
                    .unwrap(),
                })
                .unwrap(),
            None,
            |_, head| previewed(head, &w.ids),
        )
        .and_then(PreparedPreview::settled)
        .unwrap();
    let ran = w.ran.take();
    w.maker.publish_preview(staged).unwrap();
    (total, ran)
}

fn acted_again(w: &World) -> (i64, Vec<usize>) {
    let ops = vec![
        CutOp::SetBlankSide {
            blank: w.ids[0],
            side: 10,
        },
        CutOp::SetBlankSide {
            blank: w.ids[1],
            side: 20,
        },
    ];
    let shown = w.maker.preview(
        Cut {
            ops: worth_query_decl::BoundedVec::new(ops.clone()).unwrap(),
        },
        |_, head| previewed(head, &w.ids),
    );
    let ran = w.ran.take();
    cut(&w.maker, MAIN, ops);
    (shown.unwrap(), ran)
}

const DOORS: [(&str, Land); 6] = [
    ("merge", merged),
    ("fast-forward", fast_forwarded),
    ("revert", reverted),
    ("cherry-pick", picked),
    ("staged action", published),
    ("the same action again", acted_again),
];

pub(super) const CAUSES: CausalBudget = CausalBudget {
    max_depth: 4,
    max_nodes: 32,
};

/// Why the total is what it is, and what a change to a side reaches.
pub(super) fn causes(
    pin: &PinnedSnapshot<Mill>,
    ids: &[Id],
) -> (DerivedCauseTree<FieldId>, ImpactReport<FieldId>) {
    let why = pin.why_derived(ids[0], Blank::TOTAL, CAUSES).unwrap();
    let why = why.expect("the total's causes were saved");
    assert_eq!(why.edges.len(), 6, "three areas, each from its own side");
    let reached = pin.impact(ids[2], Blank::SIDE, CAUSES).unwrap();
    let area = (ids[2].id(), Blank::AREA.id());
    assert_eq!(reached.derived, [area, (ids[0].id(), Blank::TOTAL.id())]);
    (why, reached)
}

#[test]
fn landing_a_previewed_state_runs_no_producer_then_or_after_a_cold_reopen() {
    for (door, land) in DOORS {
        // The same history, never previewed by a reader of the total.
        let control = World::new();
        land(&control);
        worth_query_ops::OpsHome::new(&control.home)
            .reclaim_pages()
            .unwrap();
        let expected = control.read();
        assert_eq!(expected.1, [0, 1, 2, TOTAL], "{door}: nothing was kept");
        let pin = control.maker.pin().unwrap();
        let expected_causes = causes(&pin, &control.ids);

        let w = World::new();
        assert_eq!(land(&w), (expected.0, vec![0, 1, 2, TOTAL]), "{door}");
        assert_eq!(w.read(), (expected.0, vec![]), "{door}: on landing");
        let pin = w.maker.pin().unwrap();
        assert_eq!(pin.commit(), control.maker.pin().unwrap().commit());
        assert_eq!(causes(&pin, &w.ids), expected_causes, "{door}");
        drop(pin);

        let w = w.reopened::<Mill>();
        let writes = worth_query_ops::OpsHome::new(&w.home)
            .media_counters()
            .writes;
        assert_eq!(w.read(), (expected.0, vec![]), "{door}: cold");
        assert_eq!(
            worth_query_ops::OpsHome::new(&w.home)
                .media_counters()
                .writes,
            writes,
            "{door}"
        );
        let pin = w.maker.pin().unwrap();
        assert_eq!(causes(&pin, &w.ids), expected_causes, "{door}: cold");
    }
}

/// The inheritance edge a new child brings decides nothing about older rows.
#[test]
fn a_merge_that_brings_a_co_disclosed_child_is_adopted_too() {
    let w = World::new();
    w.set(MAIN, 1, 20);
    let blank = w.ids[0];
    cut(
        &w.maker,
        w.work,
        vec![
            CutOp::SetBlankSide { blank, side: 10 },
            CutOp::InsertChip { blank },
        ],
    );
    assert_eq!(w.review(), (100 + 400 + 9, vec![0, 1, 2, TOTAL]));
    w.merge();
    assert_eq!(w.read(), (100 + 400 + 9, vec![]));
}

#[test]
fn adopting_an_answer_saves_what_it_demanded_too() {
    let w = World::new();
    merged(&w);
    assert_eq!(w.read(), (100 + 400 + 9, vec![]));
    let w = w.reopened::<Mill>();
    w.set(MAIN, 2, 5);
    let (total, ran) = w.read();
    assert_eq!(total, 100 + 400 + 25);
    assert_eq!(ran, [2, TOTAL], "the other areas were saved");
}

#[test]
fn an_approved_merge_reuses_its_first_inspection_at_every_later_step() {
    let w = World::<ReviewedMill>::with(config());
    let reviewer = session(&w.home, "reviewer");
    let (branches, work) = (w.maker.branches(), w.work);
    grant(
        &w.home,
        ("work", reviewer.principal()),
        &[OWNER, &[Ability::Approve]].concat(),
        GrantTarget::Branch(work),
    );
    w.set(work, 0, 10);
    let inspect = || {
        let review = branches
            .review(worth_query_host::ReviewTarget::Merge(work))
            .unwrap();
        let total = review.with_candidate(|head| previewed(head, &w.ids));
        (total.unwrap(), w.ran.take(), review)
    };
    let (total, first, review) = inspect();
    assert_eq!((total, first), (113, vec![0, 1, 2, TOTAL]));
    assert!(branches
        .merge_branch(work, Some(review.digest().unwrap()), None)
        .is_err());
    reviewer
        .branches()
        .approve(review.proposal().unwrap())
        .unwrap();
    // The lander looks again at what it is about to publish.
    let (total, again, approved) = inspect();
    assert_eq!((total, again), (113, vec![]));
    assert_eq!(approved.digest().unwrap(), review.digest().unwrap());
    branches
        .merge_branch(work, Some(approved.digest().unwrap()), None)
        .unwrap();
    assert_eq!(w.read(), (113, vec![]));
}

#[test]
fn a_crash_keeps_an_adopted_answer_or_recomputes_it_and_the_store_scrubs_clean() {
    // A memo save waits for no sync of its own: the next commit makes it last.
    for (synced, ran) in [(true, vec![]), (false, vec![0, 1, 2, TOTAL])] {
        let w = World::new();
        let (total, _) = merged(&w);
        assert_eq!(w.read(), (total, vec![]));
        if synced {
            w.set(w.work, 2, 30);
        }
        let who = w.maker.principal();
        w.disk.crash();
        drop((w.maker, w.home));
        let w = World::<Mill>::found(w.disk, who, w.ids, w.work);
        assert_eq!(w.read(), (total, ran), "synced: {synced}");
        let scrub = worth_query_ops::OpsHome::new(&w.home)
            .scrub_step(usize::MAX)
            .unwrap();
        assert!(scrub.completed_pass && scrub.corrupt_chunks.is_empty());
    }
}

#[test]
fn the_operator_can_separate_question_previews_from_released_hits() {
    for (land, merge) in [(merged as Land, true), (published as Land, false)] {
        let w = World::new();
        let pin = w.maker.pin().unwrap();
        let question = Totalled::Areas(w.ids.clone());
        let sample = || {
            worth_query_ops::OpsHome::new(&w.home)
                .diagnostics()
                .question_stats::<Total>(&pin, Some(&question))
                .unwrap()
        };
        let before = sample();
        let (value, ran) = land(&w);
        assert_eq!(ran, [0, 1, 2, TOTAL]);
        let shown = sample().since(before).unwrap();
        assert_eq!(
            (
                shown.settlement.executions,
                shown.settlement.preview_executions,
                shown.memo_hits
            ),
            (0, 1, 0)
        );
        assert_eq!(
            shown.settlement.attempts.merge_preview.executions,
            u64::from(merge)
        );
        assert_eq!(
            shown.settlement.attempts.commit_preview.executions,
            u64::from(!merge)
        );
        assert_eq!(w.read(), (value, vec![]));
        let landed = sample().since(before).unwrap();
        assert_eq!(
            (
                landed.memo_hits,
                landed.settlement.attempts.canonical.replays
            ),
            (1, 1)
        );
    }
}
