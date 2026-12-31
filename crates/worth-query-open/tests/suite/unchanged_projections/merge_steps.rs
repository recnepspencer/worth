//! A merge is reviewed, tried as a candidate and landed, each step on rows
//! it works out for itself. Together they run a producer once, and only
//! while the heads, the choices and the reader stay the same.
use super::super::fixture::grant;
use super::*;
use worth_query_decl::lowering::WorthRow;
use worth_query_host::{ApprovalDigest, ConflictReview, GrantTarget, LandingOutcome, Side};
use worth_query_ops::OpsReadExt;

type Runs = Vec<(&'static str, u64)>;

/// The shapes a candidate of `review`, as chosen, would land.
fn tried(review: &ConflictReview<Drives>, rig: Rig) -> [Option<u64>; 2] {
    review.with_candidate(|head| shapes(head, rig)).unwrap()
}

#[test]
fn review_candidate_and_landing_run_an_affected_producer_once_together() {
    for (workers, idler) in WAYS {
        let at = format!("{workers} workers, idler {idler}");
        let w = World::new(workers, idler);
        let work = w.diverged(300);
        let landed = [Some(2 * WIDTH), Some(600)];

        let review =
            w.s.branches()
                .review(worth_query_host::ReviewTarget::Merge(work))
                .unwrap();
        assert_eq!(w.ran.take(), driven_by(300), "{at}");
        for _ in 0..2 {
            assert_eq!(tried(&review, w.rig), landed);
        }
        assert_eq!(w.shapes(), [Some(2 * WIDTH), Some(2 * TRAVEL)]);
        let digest = Some(review.digest().unwrap());
        (w.s.branches()).merge_branch(work, digest, None).unwrap();
        assert_eq!(w.shapes(), landed);
        assert_eq!(w.ran.take(), [], "already run for the review: {at}");

        let w = w.reopen();
        assert_eq!(w.shapes(), landed);
        assert_eq!(w.ran.take(), [], "{at}");
        // What was landed from the review is a head like any other.
        w.set(MAIN, WIDTH, 500);
        assert_eq!(w.ran.take(), driven_by(500), "{at}");
        assert_eq!(w.shapes(), [Some(2 * WIDTH), Some(1000)]);
    }
}

#[test]
fn a_merge_landed_unreviewed_runs_an_affected_producer_once() {
    let w = World::new(1, 0);
    let work = w.diverged(300);
    (w.s.branches()).merge_branch(work, None, None).unwrap();
    assert_eq!(w.ran.take(), driven_by(300));
    assert_eq!(w.shapes(), [Some(2 * WIDTH), Some(600)]);
}

#[test]
fn a_reviewed_replay_runs_an_affected_producer_once() {
    for (workers, idler) in WAYS {
        let at = format!("{workers} workers, idler {idler}");
        let w = World::new(workers, idler);
        let branches = w.s.branches();
        let work = branches.create("work").unwrap();
        let selected = w.set(work, WIDTH, 300).unwrap();
        w.ran.take();

        let review = branches
            .review(worth_query_host::ReviewTarget::CherryPick(selected))
            .unwrap();
        let seen = review.with_candidate(|head| shapes(head, w.rig)).unwrap();
        assert_eq!(seen, [Some(2 * WIDTH), Some(600)]);
        let LandingOutcome::Landed { receipt } = review.commit(None, None).unwrap() else {
            panic!("cherry-pick did not land");
        };
        let picked = receipt.commit().unwrap();
        assert_eq!(w.ran.take(), driven_by(300), "{at}");
        assert_eq!(w.shapes(), seen);

        let review = branches
            .review(worth_query_host::ReviewTarget::Revert(picked))
            .unwrap();
        let seen = review.with_candidate(|head| shapes(head, w.rig)).unwrap();
        assert_eq!(seen, [Some(2 * WIDTH), Some(2 * TRAVEL)]);
        review.commit(None, None).unwrap();
        assert_eq!(w.ran.take(), driven_by(TRAVEL), "{at}");
        assert_eq!(w.shapes(), seen);

        let w = w.reopen();
        assert_eq!((w.shapes(), w.ran.take()), (seen, vec![]), "{at}");
    }
}

#[test]
fn a_moved_head_is_settled_from_its_own_rows() {
    // The source moves, then the target does, after each was reviewed.
    let w = World::new(1, 0);
    let branches = w.s.branches();
    let work = w.diverged(300);
    let review = branches
        .review(worth_query_host::ReviewTarget::Merge(work))
        .unwrap();
    let stale: ApprovalDigest = review.digest().unwrap();
    w.set(work, WIDTH, 400);
    w.ran.take();
    assert!(branches.merge_branch(work, Some(stale), None).is_err());
    let review = branches
        .review(worth_query_host::ReviewTarget::Merge(work))
        .unwrap();
    assert_eq!(tried(&review, w.rig), [Some(2 * WIDTH), Some(800)]);
    assert_eq!(w.ran.take(), driven_by(400));

    let stale = review.digest().unwrap();
    let other = rig(&w.s, SCOPE, 0);
    w.ran.take();
    let refused = review.with_candidate(|head| shapes(head, w.rig));
    assert!(refused.is_err());
    assert!(branches.merge_branch(work, Some(stale), None).is_err());
    branches.merge_branch(work, None, None).unwrap();
    assert_eq!(w.ran.take(), driven_by(400));
    assert_eq!(w.shapes(), [Some(2 * WIDTH), Some(800)]);
    let pin = w.s.pin().unwrap();
    let untouched = [Some(2 * WIDTH), Some(2 * TRAVEL)];
    assert_eq!(shapes(&pin, other).unwrap(), untouched);
}

#[test]
fn a_changed_choice_runs_only_what_reads_it() {
    let w = World::new(1, 0);
    let branches = w.s.branches();
    let work = branches.create("work").unwrap();
    w.set(work, 8, 300);
    w.set(MAIN, 7, TRAVEL);
    let blocked = branches
        .review(worth_query_host::ReviewTarget::Merge(work))
        .unwrap();
    let [conflict] = blocked.conflicts() else {
        panic!("only the width is disputed")
    };
    let chosen = |side| {
        let mut choices = blocked.clone_merge().unwrap();
        choices.resolve(conflict, side).unwrap();
        choices
    };
    let ([source, target], mut last) = ([Side::Source, Side::Target].map(chosen), None);
    w.ran.take();
    for (choices, width, ran) in [
        (
            &source,
            8,
            vec![
                "annotate", "annotate", "project", "project", "shape", "shape",
            ],
        ),
        // The travel still reads 300, from a settings row that differs.
        (&target, 7, vec!["project", "project"]),
    ] {
        let review = {
            let mut _r = choices.clone_merge().unwrap();
            _r.refresh().unwrap();
            _r
        };
        let seen = tried(&review, w.rig);
        assert_eq!(seen, [Some(2 * width), Some(600)]);
        let taken = w.ran.take();
        let names: Vec<_> = taken.into_iter().map(|(name, _)| name).collect();
        assert_eq!(names, ran, "width {width}");
        last = Some((review, seen));
    }
    let (choices, seen) = last.unwrap();
    branches
        .ref_transaction()
        .unwrap()
        .land(choices.clone_merge().unwrap(), None)
        .unwrap();
    assert_eq!((w.shapes(), w.ran.take()), (seen, vec![]));
}

const HIDDEN: ScopeKey = ScopeKey::__from_raw_storage(1);

/// What a reviewer who cannot see the machine in [`HIDDEN`] learns of a
/// merge that moves its travel to `hidden`, after the owner reviewed it if
/// `owned`: the shapes, dimensions and landed parts it is shown, and what
/// ran for it that it may know of.
fn reviewed_by_outsider(hidden: u64, owned: bool) -> ([Option<u64>; 2], Vec<u64>, usize, Runs) {
    let w = World::new(1, 0);
    grant(
        &w.home,
        ("maker@hidden", w.s.principal()),
        OWNER,
        GrantTarget::Scope(HIDDEN),
    );
    let secret = rig(&w.s, HIDDEN, 0);
    let outsider = principal(&w.home, "outsider", OWNER);
    let outsider = w.home.session(outsider).unwrap();
    let branches = w.s.branches();
    let work = branches.create("work").unwrap();
    set(&w.s, work, secret, WIDTH, hidden);
    w.set(work, WIDTH, 300);
    rig(&w.s, SCOPE, 0);
    if owned {
        let _ = branches
            .review(worth_query_host::ReviewTarget::Merge(work))
            .unwrap();
    }
    w.ran.take();

    let before_pin = outsider.pin().unwrap();
    let review = outsider
        .branches()
        .review(worth_query_host::ReviewTarget::Merge(work))
        .unwrap();
    let (shown, dimensions, parts) = review
        .with_candidate(|head| {
            assert!(head.output::<Shape>(secret.features[1]).is_err());
            let dimensions = head
                .query_with(Dimensions, worth_query_host::QueryOptions::All)?
                .into_rows();
            let values = dimensions
                .iter()
                .map(|row| Ok(row.decode()?.value))
                .collect::<Result<_, Error>>()?;
            let parts = head
                .diff_from(&before_pin)?
                .into_iter()
                .filter(|r| r.row == Settings::ROW_NAME)
                .count();
            Ok((shapes(head, w.rig)?, values, parts))
        })
        .unwrap();
    let mut ran = w.ran.take();
    ran.retain(|(_, value)| *value != hidden);

    // The landing takes the hidden rows as they are, whoever reviewed them.
    branches.merge_branch(work, None, None).unwrap();
    let pin = w.s.pin().unwrap();
    assert_eq!(w.shapes(), [Some(2 * WIDTH), Some(600)]);
    let landed = [Some(2 * WIDTH), Some(2 * hidden)];
    assert_eq!(shapes(&pin, secret).unwrap(), landed);
    (shown, dimensions, parts, ran)
}

#[test]
fn a_reviewer_learns_nothing_of_hidden_rows_or_of_another_readers_review() {
    let expected = reviewed_by_outsider(900, false);
    assert_eq!(expected.0, [Some(2 * WIDTH), Some(600)]);
    assert_eq!(expected.2, 1);
    for (hidden, owned) in [(901, false), (900, true), (901, true)] {
        assert_eq!(reviewed_by_outsider(hidden, owned), expected);
    }
}

/// Commits, previews and merges in a scripted disorder, against a model
/// that knows only which setting each part takes.
#[test]
fn any_history_of_edits_and_merges_shows_what_its_rows_say() {
    for seed in 1..=6_u64 {
        let w = World::new(1 + (seed % 3) as usize, seed % 2);
        let branches = w.s.branches();
        let rigs = [w.rig, rig(&w.s, SCOPE, 1)];
        let mut main = [[WIDTH, TRAVEL]; 2];
        let mut state = seed;
        let mut next = move |below: u64| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            (state >> 33) % below
        };
        for round in 0..12 {
            let work = branches.create(&format!("work {round}")).unwrap();
            let mut side = main;
            // One side writes each setting, so no merge is disputed. A
            // value may well be the one already there.
            let ours = next(4) as usize;
            for at in 0..4 {
                let (of, setting) = (at / 2, at % 2);
                let values = if at == ours { &mut main } else { &mut side };
                values[of][setting] = 1 + next(3);
                let [width, travel] = values[of];
                let branch = if at == ours { MAIN } else { work };
                set(&w.s, branch, rigs[of], width, travel);
                if next(3) == 0 {
                    let _ = branches
                        .review(worth_query_host::ReviewTarget::Merge(work))
                        .unwrap();
                }
            }
            let mut merged = side;
            merged[ours / 2][ours % 2] = main[ours / 2][ours % 2];
            let expected = merged.map(|values| values.map(|value| Some(2 * value)));
            if next(2) == 0 {
                let review = branches
                    .review(worth_query_host::ReviewTarget::Merge(work))
                    .unwrap();
                assert!(review.conflicts().is_empty());
                assert_eq!(rigs.map(|rig| tried(&review, rig)), expected);
            }
            branches.merge_branch(work, None, None).unwrap();
            main = merged;
            let pin = w.s.pin().unwrap();
            let shown = rigs.map(|rig| shapes(&pin, rig).unwrap());
            assert_eq!(shown, expected, "seed {seed}, round {round}");
            let dimensions = pin
                .query_with(Dimensions, worth_query_host::QueryOptions::All)
                .unwrap()
                .into_rows();
            let dimensions = dimensions.iter().map(|row| row.decode().unwrap().value);
            let mut values = main.concat();
            values.sort_unstable();
            assert_eq!(dimensions.collect::<Vec<_>>(), values);
        }
    }
}
