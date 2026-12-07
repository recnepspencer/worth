//! An approved candidate remains an owned predecessor on the serving branch.
use super::{readers::ObserveOutput, *};

#[test]
fn a_warm_materialized_approval_supports_the_first_preserving_edit() {
    let _gauges = GaugeSettlement::enable();
    let path = temp_home("materialized-preserve-warm");
    let workshop = land_materialized_review(Some(&path));
    assert_warm_preserving_edit(&workshop);
    workshop.close();
    std::fs::remove_dir_all(path).unwrap();
}

#[test]
fn a_memory_materialized_approval_supports_the_first_preserving_edit() {
    let _gauges = GaugeSettlement::enable();
    let workshop = land_materialized_review(None);
    assert_warm_preserving_edit(&workshop);

    let session = workshop.session();
    let undo = session.undo();
    undo.undo(undo.cursor().unwrap().head).unwrap();
    session
        .run(ObserveOutput {
            part: 3,
            expected: 21,
        })
        .expect("the current and prior readers agree on the approved output");
    drop(session);
    workshop.close();
}

fn assert_warm_preserving_edit(workshop: &Workshop) {
    let session = workshop.session();
    let undo = session.undo();
    let approved = undo.cursor().unwrap().head;
    publish_width(&session, 3, 9);
    assert_eq!(measure(workshop, &session, 3), 0);
    assert_eq!(footprint(&session, 3), Some(27));
    let edited = undo.cursor().unwrap().head;
    let restored = undo.undo(edited).unwrap();
    assert_eq!(
        restored.current_head.selected_commit(),
        approved.selected_commit()
    );
    assert_current_output(workshop, &session, 21);
    let restored = undo.redo(restored.current_head).unwrap();
    assert_eq!(
        restored.current_head.selected_commit(),
        edited.selected_commit()
    );
    assert_current_output(workshop, &session, 27);
}

#[test]
fn a_cold_materialized_approval_supports_the_first_preserving_edit() {
    let _gauges = GaugeSettlement::enable();
    let path = temp_home("materialized-preserve-cold");
    land_materialized_review(Some(&path)).close();
    let workshop = open(Some(&path), &Trace::default(), None);
    let session = workshop.session();
    assert_eq!(footprint(&session, 3), Some(21));
    let undo = session.undo();
    let approved = undo.cursor().unwrap().head;
    assert_eq!(
        measure(&workshop, &session, 3),
        0,
        "the cold approved output is current"
    );
    assert_eq!(undo.cursor().unwrap().head, approved);
    edit_leaf(&session, 9);
    assert_eq!(
        measure(&workshop, &session, 3),
        1,
        "the cold edit preserves its output"
    );
    assert_eq!(footprint(&session, 3), Some(27));
    let output = undo.cursor().unwrap().head;
    let authored = undo.undo(output).unwrap();
    let restored = undo.undo(authored.current_head).unwrap();
    assert_eq!(
        restored.current_head.selected_commit(),
        approved.selected_commit()
    );
    assert_eq!(measure(&workshop, &session, 3), 0);
    assert_eq!(footprint(&session, 3), Some(21));
    let redone = undo.redo(restored.current_head).unwrap();
    let restored = undo.redo(redone.current_head).unwrap();
    assert_eq!(
        restored.current_head.selected_commit(),
        output.selected_commit()
    );
    assert_current_output(&workshop, &session, 27);
    drop(session);
    workshop.close();

    let workshop = open(Some(&path), &Trace::default(), None);
    let session = workshop.session();
    assert_current_output(&workshop, &session, 27);
    publish_width(&session, 3, 11);
    assert_current_output(&workshop, &session, 33);
    drop(session);
    workshop.close();
    std::fs::remove_dir_all(path).unwrap();
}

#[test]
fn current_and_prior_readers_agree_on_the_approved_output_warm_and_cold() {
    let _gauges = GaugeSettlement::enable();
    for reopen in [false, true] {
        let path = temp_home(if reopen {
            "materialized-read-cold"
        } else {
            "materialized-read-warm"
        });
        let mut workshop = land_materialized_review(Some(&path));
        if reopen {
            checkpoint(&workshop);
            workshop.close();
            workshop = open(Some(&path), &Trace::default(), None);
        }
        let session = workshop.session();
        session
            .run(ObserveOutput {
                part: 3,
                expected: 21,
            })
            .expect("the current and prior readers agree at the approved head");
        assert_current_output(&workshop, &session, 21);
        drop(session);
        workshop.close();
        std::fs::remove_dir_all(path).unwrap();
    }
}

fn land_materialized_review(path: Option<&Path>) -> Workshop {
    let workshop = open(path, &Trace::default(), None);
    let session = workshop.session();
    seed(&session);
    let main = session.branch();
    let side = cut(&session, main, "side");
    let on_side = session.clone().on_branch(side);
    publish_width(&on_side, 3, 7);
    publish_width(&session, 2, 4);
    assert_eq!(footprint(&on_side, 2), Some(8));
    assert_eq!(footprint(&on_side, 3), Some(21));
    assert_eq!(footprint(&session, 2), Some(14));
    assert_eq!(footprint(&session, 3), Some(6));
    let sibling = cut(&session, main, "sibling");
    let on_sibling = session.clone().on_branch(sibling);
    let branches = session.branches();
    let proposal = propose(&session, side);
    let candidate = branches.materialize_review(proposal.id()).unwrap();
    let inspected = branches.disclose_head(candidate.branch()).unwrap();
    let foreign = RefSpec::Commit(candidate.review_branch_head);
    assert!(branches.resolve_ref(&foreign).is_err());
    let packet = branches.review_packet(proposal.id()).unwrap();
    let head = branches.observe(main).unwrap().revision();
    let approved = branches
        .approve_merge(main, &proposal, packet.digest(), head, key("approve"))
        .unwrap();
    assert_eq!(approved.settled_commit(), Some(&inspected));
    assert!(branches.observe(candidate.branch()).is_err());
    assert!(on_side.branches().resolve_ref(&foreign).is_err());
    assert_eq!(footprint(&on_side, 2), Some(8));
    assert_eq!(footprint(&on_side, 3), Some(21));
    assert_eq!(footprint(&session, 3), Some(21));
    assert!(on_sibling.branches().resolve_ref(&foreign).is_err());
    on_sibling
        .run(ObserveOutput {
            part: 3,
            expected: 6,
        })
        .expect("the sibling readers agree on their own output");
    measure(&workshop, &on_sibling, 3);
    assert_eq!(footprint(&on_sibling, 3), Some(6));
    drop(on_sibling);
    drop(on_side);
    drop(session);
    workshop
}

#[track_caller]
fn publish_width(session: &Session<'_>, part: u64, width: u64) {
    let result = session
        .batch()
        .ordered()
        .run(width, |draft| {
            draft.push_stage::<FootprintGraph, _>(WidenAndMeasure { part, width });
            Ok::<_, std::convert::Infallible>(())
        })
        .map(Result::unwrap)
        .unwrap();
    assert!(
        matches!(result, WorthQueryEditEnvelopeOutcome::Committed(_)),
        "the coupled width edit commits: {result:?}"
    );
}

#[track_caller]
fn assert_current_output(workshop: &Workshop, session: &Session<'_>, expected: u64) {
    assert_eq!(measure(workshop, session, 3), 0);
    assert_eq!(footprint(session, 3), Some(expected));
}
