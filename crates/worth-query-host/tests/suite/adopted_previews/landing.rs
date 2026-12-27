//! Landing what a preview showed runs nothing the preview ran, through every
//! door that lands one, and leaves the same answers and causes on disk as
//! computing them on the landed commit.

use super::*;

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
    let (shown, total) = branches
        .review_cherry_pick(selected)
        .unwrap()
        .inspect(|head| {
            assert_eq!(head.query_all(Sided { side: 10 })?.len(), 1);
            w.ran.previewed(head, &w.ids)
        })
        .unwrap();
    assert_eq!(total, 100 + 400 + 9);
    let ran = w.ran.take();
    assert!(branches.land_cherry_pick(shown).unwrap().changed());
    (total, ran)
}

fn reverted(w: &World) -> (i64, Vec<usize>) {
    for (at, side) in [(0, 10), (1, 20)] {
        w.set(MAIN, at, side);
    }
    w.set(MAIN, 2, 30);
    let selected = w.maker.pin().unwrap().commit();
    let branches = w.maker.branches();
    let review = branches.review_revert(selected).unwrap();
    let (shown, total) = review
        .inspect(|head| w.ran.previewed(head, &w.ids))
        .unwrap();
    let ran = w.ran.take();
    assert!(branches.land_revert(shown).unwrap().changed());
    (total, ran)
}

fn published(w: &World) -> (i64, Vec<usize>) {
    let (total, staged) = w
        .maker
        .prepare_preview::<Cut, _, _>(
            Run::Fresh,
            w.maker.principal(),
            None,
            |d| {
                d.set(w.ids[0], Blank::SIDE, 10)?;
                d.set(w.ids[1], Blank::SIDE, 20)
            },
            |_, head| w.ran.previewed(head, &w.ids),
        )
        .and_then(PreparedPreview::settled)
        .unwrap();
    let ran = w.ran.take();
    w.maker.publish_preview(staged).unwrap();
    (total, ran)
}

fn acted_again(w: &World) -> (i64, Vec<usize>) {
    let write = |d: &mut worth_query_host::Draft<'_, Mill, Cut>| {
        d.set(w.ids[0], Blank::SIDE, 10)?;
        d.set(w.ids[1], Blank::SIDE, 20)
    };
    let who = w.maker.principal();
    let shown = w
        .maker
        .preview_act::<Cut, _, _>(who, None, write, |_, head| w.ran.previewed(head, &w.ids));
    let ran = w.ran.take();
    cut(&w.maker, MAIN, write);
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
        control.home.storage().reclaim_pages().unwrap();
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

        let ran = Ran::default();
        let (home, maker, ids) = w.reopened::<Mill>();
        let pin = maker.pin().unwrap();
        let writes = home.media_counters().writes;
        let total = ran.persisted::<_, Area>(&home, &pin, &ids);
        assert_eq!((total, ran.take()), (expected.0, vec![]), "{door}: cold");
        assert_eq!(home.media_counters().writes, writes, "{door}");
        assert_eq!(causes(&pin, &ids), expected_causes, "{door}: cold");
    }
}

/// The inheritance edge a new child brings decides nothing about older rows.
#[test]
fn a_merge_that_brings_a_co_disclosed_child_is_adopted_too() {
    let w = World::new();
    w.set(MAIN, 1, 20);
    let blank = w.ids[0];
    cut(&w.maker, w.work, |d| {
        d.set(blank, Blank::SIDE, 10)?;
        d.insert(Chip { blank })
    });
    assert_eq!(w.review(), (100 + 400 + 9, vec![0, 1, 2, TOTAL]));
    w.merge();
    assert_eq!(w.read(), (100 + 400 + 9, vec![]));
}

#[test]
fn adopting_an_answer_saves_what_it_demanded_too() {
    let w = World::new();
    merged(&w);
    assert_eq!(w.read(), (100 + 400 + 9, vec![]));
    let ran = Ran::default();
    let (home, maker, ids) = w.reopened::<Mill>();
    cut(&maker, MAIN, |d| d.set(ids[2], Blank::SIDE, 5));
    let total = ran.persisted::<_, Area>(&home, &maker.pin().unwrap(), &ids);
    assert_eq!(total, 100 + 400 + 25);
    assert_eq!(ran.take(), [2, TOTAL], "the other areas were saved");
}

#[test]
fn an_approved_merge_reuses_its_first_inspection_at_every_later_step() {
    let disk = RamDisk::new();
    let home = open::<ReviewedMill>(&disk, config());
    let (maker, reviewer) = (session(&home, "maker"), session(&home, "reviewer"));
    let ids = seeded(&home, || blanks(&maker));
    let branches = maker.branches();
    let work = branches.create("work").unwrap();
    cut(&maker, work, |d| d.set(ids[0], Blank::SIDE, 10));
    let ran = Ran::default();
    let inspect = || {
        let review = branches.preview_merge(work, None).unwrap();
        let total = review.with_candidate(&review.resolutions(), |head| ran.previewed(head, &ids));
        (total.unwrap(), ran.take(), review)
    };
    let (total, first, review) = inspect();
    assert_eq!((total, first), (113, vec![0, 1, 2, TOTAL]));
    assert!(branches
        .merge_branch(work, None, Some(review.digest()), None)
        .is_err());
    reviewer.branches().approve(review.proposal()).unwrap();
    // The lander looks again at what it is about to publish.
    let (total, again, approved) = inspect();
    assert_eq!((total, again), (113, vec![]));
    assert_eq!(approved.digest(), review.digest());
    branches
        .merge_branch(work, None, Some(approved.digest()), None)
        .unwrap();
    let total = ran.persisted::<_, Area>(&home, &maker.pin().unwrap(), &ids);
    assert_eq!((total, ran.take()), (113, vec![]));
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
        let home = open::<Mill>(&w.disk, config());
        let pin = home.session(who).unwrap().pin().unwrap();
        let adopted = w.ran.persisted::<_, Area>(&home, &pin, &w.ids);
        assert_eq!((adopted, w.ran.take()), (total, ran), "synced: {synced}");
        let scrub = home.storage().scrub_step(usize::MAX).unwrap();
        assert!(scrub.completed_pass && scrub.corrupt_chunks.is_empty());
    }
}
