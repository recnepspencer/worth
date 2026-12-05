//! An ordered edit reopens the outline chain when a later stage changes its input.
use super::*;

use super::outline_link::{LinkEffect, ReadOutlineLinks};

fn sketches() -> Sketches {
    sketches_with_link_effect(None)
}

fn sketches_with_link_effect(link_effect: Option<LinkEffect>) -> Sketches {
    let clock = WorthQueryAdmissionClock::system();
    Sketches {
        home: program::open_with_decision_inputs(&clock, link_effect),
        clock,
        path: None,
        edits: Cell::new(0),
    }
}

#[test]
fn an_outline_can_create_and_preserve_after_reading_the_same_relation_field() {
    let sketches = sketches();
    sketches.draw(&["a"]);
    let initial = sketches.outline().expect("create publishes an outline");
    assert_eq!(initial.runs, 1);
    assert_eq!(initial.captured, "1/a#1=unsolved");

    sketches.solve("a", Solved::Approximate(7));
    let preserved = sketches.outline().expect("preserve publishes an outline");
    assert_eq!(preserved.runs, 2);
    assert_eq!(preserved.captured, "1/a#1=approximate 7");
}

fn solve_two_stages(sketches: &Sketches, expected_outline_runs: u64) -> Ended {
    sketches.edit(|edit| {
        for (key, degree, expected_outline_runs) in
            [("a", 7, None), ("b", 9, Some(expected_outline_runs))]
        {
            edit.push_stage::<OutlineTree, _>(SolveElement {
                sketch: SKETCH,
                key: key.to_owned(),
                solved: Solved::Approximate(degree),
                expected_outline_runs,
            });
        }
    })
}

#[test]
fn two_element_case_changes_settle_one_outline_in_one_envelope() {
    let sketches = sketches();
    sketches.draw(&["a", "b"]);

    assert_committed(solve_two_stages(&sketches, 2));

    let outline = sketches.outline().unwrap();
    assert_eq!(outline.captured, "1/a#1=approximate 7, 1/b#2=approximate 9");
}

#[test]
fn a_successor_reads_the_outline_case_from_before_its_own_write() {
    let sketches = sketches();
    sketches.draw(&["a", "b"]);
    sketches.solve("b", Solved::Approximate(5));

    // The later edit changes the value within b's existing case. The
    // producer still checks the original case on the outline it revised.
    assert_committed(solve_two_stages(&sketches, 3));

    let outline = sketches.outline().unwrap();
    assert_eq!(outline.captured, "1/a#1=approximate 7, 1/b#2=approximate 9");
    assert_eq!(outline.runs, 3);
}

#[test]
fn a_successor_reads_a_new_edge_outside_the_outlines_writes() {
    let sketches = sketches();
    sketches.draw(&["a"]);

    assert_committed(sketches.edit(|edit| {
        edit.push_stage::<OutlineTree, _>(SolveElement {
            sketch: SKETCH,
            key: "a".to_owned(),
            solved: Solved::Approximate(7),
            expected_outline_runs: None,
        });
        edit.push_stage::<OutlineTree, _>(Draw {
            sketch: SKETCH,
            keys: vec!["b".to_owned()],
        });
    }));

    let outline = sketches.outline().unwrap();
    assert_eq!(outline.captured, "1/a#1=approximate 7, 1/b#1=unsolved");
    // The successor replaces the first publication in this envelope.
    assert_eq!(outline.runs, 2);
}

fn link_weights(sketches: &Sketches, sketch: u64) -> Vec<u64> {
    let rows = sketches
        .session()
        .query(ReadOutlineLinks { sketch })
        .unwrap();
    let [row] = rows.as_slice() else {
        panic!("exactly one outline should resolve");
    };
    row.links.iter().map(|link| link.weight).collect()
}

#[test]
fn a_producer_can_unlink_its_outline_edge_after_reading_its_weight() {
    let sketches = sketches_with_link_effect(Some(LinkEffect::Unlink));
    sketches.draw(&["a"]);
    assert_eq!(
        link_weights(&sketches, SKETCH),
        [outline_link::INITIAL_WEIGHT]
    );

    assert_committed(sketches.try_solve("a", Solved::Approximate(7)));

    assert!(link_weights(&sketches, SKETCH).is_empty());
    assert_eq!(sketches.outline().unwrap().runs, 2);
}

#[test]
fn a_producer_can_update_its_outline_edge_after_reading_its_weight() {
    let sketches = sketches_with_link_effect(Some(LinkEffect::Increment));
    sketches.draw(&["a"]);
    let initial = outline_link::INITIAL_WEIGHT;
    assert_eq!(link_weights(&sketches, SKETCH), [initial]);

    assert_committed(sketches.try_solve("a", Solved::Approximate(7)));

    assert_eq!(link_weights(&sketches, SKETCH), [initial + 1]);
    assert_eq!(sketches.outline().unwrap().runs, 2);
}

#[test]
fn a_later_producer_cannot_change_the_edge_weight_another_producer_read() {
    use super::outline_link::peer_reader::PeerTree;
    use worth_query_host::facade::primary_graph::WorthQueryInvariantExecutionDenialKind;

    let sketches = sketches_with_link_effect(Some(LinkEffect::Increment));
    let peer = outline_link::PEER;
    assert_committed(sketches.edit(|edit| {
        edit.push_stage::<OutlineTree, _>(Draw {
            sketch: peer,
            keys: vec!["b".to_owned()],
        });
    }));
    let initial = outline_link::INITIAL_WEIGHT;
    assert_eq!(link_weights(&sketches, peer), [initial]);

    let ended = sketches.edit(|edit| {
        edit.push_stage::<PeerTree, _>(Draw {
            sketch: SKETCH,
            keys: vec![],
        });
        edit.push_stage::<OutlineTree, _>(SolveElement {
            sketch: peer,
            key: "b".to_owned(),
            solved: Solved::Approximate(7),
            expected_outline_runs: None,
        });
    });
    let denial = match ended {
        Ok(Outcome::Committed(_)) => panic!("stale relation-field support committed"),
        Ok(Outcome::Uncommitted(WorthQueryApplicationUncommitted::Denied(denial))) => denial,
        other => panic!("expected a coupled support refusal: {other:?}"),
    };
    let failure = denial
        .invariant_execution_failure()
        .unwrap_or_else(|| panic!("expected a typed support refusal: {denial:?}"));
    assert_eq!(
        failure.kind(),
        WorthQueryInvariantExecutionDenialKind::CoupledReadSupportChanged,
        "{failure:?}"
    );
    assert!(
        failure.detail().contains("application-relation-field:"),
        "{failure:?}"
    );
    assert_eq!(
        failure.affected_records().len(),
        2,
        "reader and foreign writer"
    );
    assert_eq!(link_weights(&sketches, peer), [initial]);
    assert!(sketches
        .session()
        .query(ReadOutline { sketch: SKETCH })
        .unwrap()
        .is_empty());
}
