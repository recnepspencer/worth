//! A producer's input capture resolves held names through its capture
//! reader, on a Memory and a Directory Home. What it resolved is a tracked
//! input of the output: re-owning, splitting or retiring the named record
//! reruns the capture, an edit to anything else reuses the output, and a
//! refused read refuses the edit even when the capture discards it.
use super::anchors::{anchor, captured, Anchors, Answer, Read};
use super::*;
use worth_query_decl::facade::application_naming::NameSelection;
use worth_query_host::facade::application_naming::WorthQueryDecisionNameDenial;

/// The model whose anchored output every court demands.
const MODEL: &str = "a";
/// The member every touch writes; no capture reads it.
const TOUCHED: &str = "loose";

/// Touches model `a` as one edit envelope; its anchored output settles in
/// the same commit.
fn try_touch(world: &AnchoredWorld, value: u64) -> Envelope {
    use worth_query_host::facade::historical_cursor::{
        CancellationSource, ExecutionRequest, SerialMemoryBudget, SerialRequest,
    };
    let budget = SerialMemoryBudget::new(Some(256 * 1024 * 1024));
    let funding = SerialRequest::from_memory(budget, CancellationSource::new().token(), None);
    let mut envelope = world
        .request()
        .edit_envelope()
        .ordered()
        .idempotency(format!("anchored-touch-{value}"))
        .runtime_stages(world.host());
    envelope.push_stage::<Graph, _>(Intent {
        model: MODEL.to_owned(),
        member: TOUCHED.to_owned(),
        value,
    });
    envelope
        .execute_performed(ExecutionRequest::serial(&funding))
        .unwrap()
}

/// Touches model `a`; its anchored output is settled in the same edit.
fn touch(world: &AnchoredWorld, value: u64) {
    let outcome = try_touch(world, value);
    assert!(
        matches!(outcome, Envelope::Committed(_)),
        "touch {value}: {outcome:?}"
    );
}

/// Touches model `a` and expects the edit refused with no effect.
fn refused_touch(world: &AnchoredWorld, value: u64) {
    let before = (world.member_value(TOUCHED), runs(world));
    let outcome = try_touch(world, value);
    assert!(
        !matches!(outcome, Envelope::Committed(_)),
        "touch {value}: {outcome:?}"
    );
    assert_eq!(
        (world.member_value(TOUCHED), runs(world)),
        before,
        "touch {value}: no effect"
    );
}

/// How many decisions have published model `a`'s anchored output.
fn runs(world: &AnchoredWorld) -> u64 {
    world.member_value(&output_key(MODEL))
}

fn exact(key: &str, value: u64) -> Answer {
    Answer::Exact {
        key: key.to_owned(),
        value,
    }
}

fn anywhere(held: WorthQueryName<Member>) -> Read {
    Read::Anywhere(held, NameSelection::Exact)
}

fn reads(reads: Vec<Read>) -> Anchors {
    Anchors {
        reads,
        discard: false,
    }
}

/// Splits `body` by `tool` into `left`, which model `a` owns, and `right`,
/// which model `b` owns.
fn split_body(tool: WorthQueryName<Member>) -> Plan {
    Plan {
        reads: keys(&["body"]),
        deletes: keys(&["body"]),
        creates: keys(&["left", "right"]),
        owners: vec![("right".into(), "b".into())],
        steps: vec![Step::Split(
            outputs::read("body"),
            vec![
                ("left".into(), piece("anchored-cut", 1, Some(tool))),
                ("right".into(), piece("anchored-cut", 2, Some(tool))),
            ],
        )],
        ..Plan::default()
    }
}

const HISTORY: Answer = Answer::Refused(WorthQueryDecisionNameDenial::CandidateNameHistory);

#[test]
fn a_capture_resolves_held_names_and_reads_the_records_on_either_store() {
    for (mut world, store) in AnchoredWorld::homes() {
        let [body, tool] = world.authored(&format!("anchored-reads-{store}"));
        world.edit_member("body", 500);
        world.edit_member("tool", 600);
        anchor(reads(vec![
            anywhere(body),
            Read::In("a".into(), body),
            Read::In("b".into(), body),
            anywhere(tool),
        ]));
        touch(&world, 1);
        let read_at = |value| {
            vec![vec![
                exact("body", value),
                exact("body", value),
                Answer::NotInOwner(vec![vec!["a".to_owned()]]),
                exact("tool", 600),
            ]]
        };
        assert_eq!(captured(), read_at(500));
        assert_eq!(runs(&world), 1);

        // Nothing the capture read changed: the output is reused.
        touch(&world, 2);
        assert_eq!(captured(), Vec::<Vec<Answer>>::new(), "{store}: reused");
        assert_eq!(runs(&world), 1);

        // A crashed Home reopens from its Journal alone: it replays both
        // captured producer envelopes, whose owned output publication
        // allocated current-ownership records, to the exact state. It may
        // capture again, and reads the same records through the same names.
        if store == "directory" {
            let state = |world: &AnchoredWorld| {
                ["body", "tool", TOUCHED].map(|key| world.member_value(key))
            };
            let before = (state(&world), runs(&world));
            world.crash_and_reopen();
            assert_eq!((state(&world), runs(&world)), before, "the replayed state");
            touch(&world, 3);
            let reopened = captured();
            assert!(
                reopened.is_empty() || reopened == read_at(500),
                "{reopened:?}"
            );
        }

        // A resolved record's field changed: the capture reads it again.
        let before = runs(&world);
        world.edit_member("body", 501);
        touch(&world, 4);
        assert_eq!(captured(), read_at(501));
        assert_eq!(runs(&world), before + 1);
    }
}

#[test]
fn re_owning_a_resolved_member_reruns_the_capture_and_an_unrelated_edit_does_not() {
    for (world, store) in AnchoredWorld::homes() {
        let [body, _] = world.authored(&format!("anchored-owner-{store}"));
        world.edit_member("body", 500);
        anchor(reads(vec![Read::In("a".into(), body)]));
        touch(&world, 1);
        assert_eq!(captured(), [vec![exact("body", 500)]]);
        world.edit_member("tool", 601);
        touch(&world, 2);
        assert_eq!(captured(), Vec::<Vec<Answer>>::new(), "{store}: reused");

        // Moving `body` to model `b` changes only the owner relation the
        // capture's `resolve_in` read.
        let source = world.model_value(MODEL);
        world.committed(
            &format!("anchored-move-{store}"),
            Plan {
                plain_reads: keys(&["body"]),
                moves: vec![("body".into(), "a".into(), "b".into())],
                ..Plan::default()
            },
        );
        assert_eq!(world.model_value(MODEL), source, "the source is unchanged");
        touch(&world, 3);
        assert_eq!(
            captured(),
            [vec![Answer::NotInOwner(vec![vec!["b".to_owned()]])]]
        );
        assert_eq!(runs(&world), 2);
        touch(&world, 4);
        assert_eq!(captured(), Vec::<Vec<Answer>>::new(), "{store}: reused");
    }
}

#[test]
fn splitting_or_retiring_a_resolved_member_refuses_its_capture_until_it_is_reanchored() {
    for (world, store) in AnchoredWorld::homes() {
        let token = format!("anchored-ended-{store}");
        let [body, tool] = world.authored(&token);
        anchor(reads(vec![anywhere(body)]));
        touch(&world, 1);
        assert_eq!(captured().len(), 1);

        // The split ends the record the output's capture resolved and
        // nothing else the output reads: the next run refuses rather than
        // publish from it.
        let source = world.model_value(MODEL);
        world.committed(&format!("{token}-split"), split_body(tool));
        assert_eq!(world.model_value(MODEL), source, "the source is unchanged");
        refused_touch(&world, 2);
        assert_eq!(captured(), [vec![HISTORY]]);
        let left = world.names(&format!("{token}-pieces"), &["left"], 1)[0];
        world.edit_member("left", 700);
        world.edit_member("tool", 600);
        anchor(reads(vec![anywhere(left), anywhere(tool)]));
        touch(&world, 3);
        assert_eq!(captured(), [vec![exact("left", 700), exact("tool", 600)]]);
        assert_eq!(runs(&world), 2);

        let source = world.model_value(MODEL);
        world.committed(&format!("{token}-retire"), candidate::retired("tool", tool));
        assert_eq!(world.model_value(MODEL), source, "the source is unchanged");
        refused_touch(&world, 4);
        assert_eq!(captured(), [vec![exact("left", 700), HISTORY]]);
        anchor(reads(vec![anywhere(left)]));
        touch(&world, 5);
        assert_eq!(captured(), [vec![exact("left", 700)]]);
        assert_eq!(runs(&world), 3);
    }
}

#[test]
fn a_refused_name_read_refuses_the_edit_even_when_the_capture_discards_it() {
    // Born only in this neighbouring world.
    let neighbour = World::install();
    neighbour.committed(
        "anchored-neighbour",
        candidate::created("elsewhere", "anchored-elsewhere"),
    );
    let elsewhere = neighbour.names("anchored-neighbour", &["elsewhere"], 0)[0];
    for (world, store) in AnchoredWorld::homes() {
        let [body, _] = world.authored(&format!("anchored-refused-{store}"));
        world.edit_member("body", 500);
        let discarding = |reads| Anchors {
            reads,
            discard: true,
        };
        anchor(discarding(vec![anywhere(body)]));
        touch(&world, 1);
        assert_eq!(captured(), [vec![exact("body", 500)]]);

        // An unknown name rests on history the edit's candidate cannot track.
        anchor(discarding(vec![anywhere(elsewhere), anywhere(body)]));
        world.edit_member("body", 501);
        refused_touch(&world, 2);
        assert_eq!(captured(), [vec![HISTORY, exact("body", 501)]]);

        // Resolving past the Preserve's work budget is refused, not answered.
        anchor(discarding(vec![Read::Exhaust(body)]));
        world.edit_member("body", 502);
        refused_touch(&world, 3);
        let spent = Answer::Refused(WorthQueryDecisionNameDenial::WorkBudgetExceeded);
        assert_eq!(captured(), [vec![spent]]);

        // The refusals stayed with their own runs.
        anchor(discarding(vec![anywhere(body)]));
        touch(&world, 4);
        assert_eq!(captured(), [vec![exact("body", 502)]]);
        assert_eq!(runs(&world), 2);
    }
}
