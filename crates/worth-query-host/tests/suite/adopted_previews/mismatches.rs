//! Nothing is adopted on trust: not for a digest, a commit id or a log
//! position. Only what an answer read decides, and exactly what moved runs.

use worth_query_host::Side;

use super::super::lean_vectors::{definition, numbers};
use super::*;

#[test]
fn a_commit_between_the_preview_and_the_landing_reruns_only_what_it_reached() {
    let w = World::new();
    w.set(w.work, 0, 10);
    assert_eq!(w.review(), (100 + 4 + 9, vec![0, 1, 2, TOTAL]));
    w.set(MAIN, 1, 20);
    assert_eq!(w.review(), (100 + 400 + 9, vec![1, TOTAL]));
    w.set(MAIN, 2, 30);
    w.merge();
    assert_eq!(w.read(), (100 + 400 + 900, vec![2, TOTAL]));
}

/// An unpublished head is stamped with the position the next commit takes.
#[test]
fn a_commit_landing_at_the_previewed_position_is_not_taken_for_the_preview() {
    let w = World::new();
    let who = w.maker.principal();
    let shown = w.maker.preview_act::<Cut, _, _>(
        who,
        None,
        |d| d.set(w.ids[0], Blank::SIDE, 10),
        |_, head| w.ran.previewed(head, &w.ids),
    );
    assert_eq!((shown.unwrap(), w.ran.take().len()), (113, 4));
    w.set(MAIN, 0, 11);
    assert_eq!(w.read(), (121 + 4 + 9, vec![0, TOTAL]));
}

/// A merge candidate goes by the commit id of the head it would replace.
#[test]
fn the_head_a_candidate_borrows_its_id_from_does_not_answer_as_the_candidate() {
    let w = World::new();
    w.set(w.work, 0, 10);
    assert_eq!(w.review().0, 113);
    assert_eq!(w.read(), (1 + 4 + 9, vec![0, TOTAL]));
}

#[test]
fn landing_another_resolution_than_the_one_inspected_reruns_the_disputed_reading() {
    let w = World::new();
    w.set(MAIN, 0, 20);
    w.set(w.work, 0, 10);
    let branches = w.maker.branches();
    let review = branches.preview_merge(w.work, None).unwrap();
    let choose = |side| {
        let mut choices = review.resolutions();
        let field = &review.field_conflicts()[0];
        review.choose(&mut choices, field, side).unwrap();
        choices
    };
    let inspect = |side| {
        let total = review.with_candidate(&choose(side), |head| w.ran.previewed(head, &w.ids));
        (total.unwrap(), w.ran.take())
    };
    assert_eq!(inspect(Side::Source), (113, vec![0, 1, 2, TOTAL]));
    branches
        .merge_branch(w.work, Some(&choose(Side::Target)), None, None)
        .unwrap();
    assert_eq!(w.read(), (413, vec![0, TOTAL]));
}

#[test]
fn a_row_entering_a_previewed_predicate_reruns_it() {
    for enters in [false, true] {
        let w = World::new();
        let twos = |r: &Confined<'_, Mill>| {
            w.ran.0.borrow_mut().push(TOTAL);
            Ok(r.query_all(Sided { side: 2 })?.len() as i64)
        };
        let reading = Reading::for_rows(b"twos", &[]).with_queries();
        w.set(w.work, 0, 2);
        let review = w.maker.branches().preview_merge(w.work, None).unwrap();
        let shown = review.with_candidate(&review.resolutions(), |head| {
            head.produce::<Total>(reading, twos)
        });
        assert_eq!((shown.unwrap(), w.ran.take()), (2, vec![TOTAL]));
        w.set(MAIN, 2, if enters { 2 } else { 7 });
        w.merge();
        let pin = w.maker.pin().unwrap();
        let landed = w.home.produce_persisted::<Total>(&pin, reading, twos);
        let ran = if enters { vec![TOTAL] } else { vec![] };
        let count = if enters { 3 } else { 2 };
        assert_eq!((landed.unwrap(), w.ran.take()), (count, ran));
    }
}

#[test]
fn other_inputs_are_another_reading() {
    let w = World::new();
    merged(&w);
    let row = [w.ids[0].id()];
    let pin = w.maker.pin().unwrap();
    let area = |reading| {
        let answer = pin.produce::<Area>(reading, |r| w.ran.area(r, (0, w.ids[0])));
        (answer.unwrap(), w.ran.take())
    };
    let known = of_area(w.ids[0], &row);
    assert_eq!(area(known.inputs(b"rounded")), (100, vec![0]));
    assert_eq!(area(known), (100, vec![]));
}

/// Each case previews blank 0 on the work branch, then may write another
/// blank before the release, the same one after it, or withdraw a right.
#[test]
fn adoption_follows_the_modelled_release_reads_and_posture() {
    let lean = include_str!("../../../../../proofs/lean/HostSoundness/ReadingDisclosure.lean");
    let vector = numbers(definition(lean, "adoptVector"));
    let mut adopted = Vec::new();
    for &[released, stands, posture] in vector.as_chunks::<3>().0 {
        let w = World::new();
        let row = [w.ids[0].id()];
        let area = |r: &Confined<'_, Mill>| w.ran.area(r, (0, w.ids[0]));
        w.set(w.work, 0, 10);
        let review = w.maker.branches().preview_merge(w.work, None).unwrap();
        let shown = review.with_candidate(&review.resolutions(), |head| {
            let shown = head.produce::<Area>(of_area(w.ids[0], &row), area)?;
            if released == 0 {
                w.set(MAIN, 2, 30);
            }
            Ok(shown)
        });
        assert_eq!(shown.is_ok(), released == 1);
        if stands == 0 {
            w.set(w.work, 0, 11);
        }
        if posture == 0 {
            disclosure::withhold(&w.home, w.maker.principal(), w.ids[1]);
        }
        w.merge();
        w.ran.take();
        let pin = w.maker.pin().unwrap();
        let landed = w
            .home
            .produce_persisted::<Area>(&pin, of_area(w.ids[0], &row), area);
        assert_eq!(landed.unwrap(), if stands == 1 { 100 } else { 121 });
        adopted.push(u64::from(w.ran.take().is_empty()));
    }
    assert_eq!(adopted, [1, 0, 0, 0]);
}
