//! An owned session commits a runtime-length batch whose stages overlap when it
//! authors them in order, whole or not at all, and once for its key.
use worth_query_decl::facade::application_program::ApplicationNoOutputGraph;
use worth_query_host::facade::{
    application_entry::{
        WorthQueryEditEnvelopeExecutionDenial, WorthQueryEditEnvelopeOutcome as Outcome,
        WorthQueryEditStageToken, WorthQueryRuntimeEditEnvelope,
    },
    primary_graph::WorthQueryOperationBodyDenial,
    WorthQueryOwnedSession,
};

use super::element::Rename;
use super::program::SketchProgram;
use super::reads::{Found, InspectElement};
use super::schema::SketchSchema;
use super::{Sketches, Store};

type Owned = WorthQueryOwnedSession<SketchSchema, SketchProgram>;
type Stages<'a, 'program> =
    WorthQueryRuntimeEditEnvelope<'a, 'program, SketchSchema, SketchProgram, u64>;
type Ended = Result<
    Outcome,
    worth_query_host::facade::WorthQueryOwnedSessionDenial<WorthQueryEditEnvelopeExecutionDenial>,
>;
type Looked = WorthQueryEditStageToken<Found, WorthQueryOperationBodyDenial>;

#[derive(Clone, Copy)]
enum Stage {
    Rename(&'static str, &'static str),
    Look(&'static str),
}

const LINE_TO_ARC: Stage = Stage::Rename("line", "arc");
const CIRCLE_TO_ELLIPSE: Stage = Stage::Rename("circle", "ellipse");
/// The renames share one binding, so each declares that it reads and writes
/// what the other does. The middle stage seeks the key the first one wrote.
const OVERLAPPING: [Stage; 3] = [LINE_TO_ARC, Stage::Look("arc"), CIRCLE_TO_ELLIPSE];

/// Authors every stage, and returns what the last look will have found.
fn author(stages: &mut Stages<'_, '_>, authored: &[Stage]) -> Option<Looked> {
    let mut looked = None;
    for stage in authored {
        match stage {
            Stage::Rename(from, to) => {
                stages.push_stage::<ApplicationNoOutputGraph, _>(Rename {
                    sketch: 1,
                    from: (*from).to_owned(),
                    to: (*to).to_owned(),
                    degree: 2,
                });
            }
            Stage::Look(key) => {
                looked = Some(
                    stages.push_stage::<ApplicationNoOutputGraph, _>(InspectElement {
                        sketch: 1,
                        key: (*key).to_owned(),
                    }),
                );
            }
        }
    }
    looked
}

fn ordered(session: &Owned, key: u64, stages: &[Stage]) -> (Ended, Option<Looked>) {
    let mut looked = None;
    let ended = session.try_with_session(|session| {
        session
            .batch()
            .ordered()
            .run(key, |draft| {
                looked = author(draft, stages);
                Ok::<(), std::convert::Infallible>(())
            })
            .map(Result::unwrap)
    });
    (ended, looked)
}

fn unordered(session: &Owned, key: u64, stages: &[Stage]) -> Ended {
    session.try_with_session(|session| {
        session
            .batch()
            .run(key, |draft| {
                drop(author(draft, stages));
                Ok::<(), std::convert::Infallible>(())
            })
            .map(Result::unwrap)
    })
}

fn assert_unchanged(sketches: &Sketches) {
    assert_eq!(sketches.list(1).view, ["circle", "line"]);
}

fn assert_committed(sketches: &Sketches) {
    assert_eq!(sketches.list(1).view, ["arc", "ellipse"]);
}

fn drawn(store: Store, label: &str) -> Sketches {
    let sketches = Sketches::open(store, label);
    sketches.draw(1, &["line", "circle"]);
    sketches
}

fn commits_once_in_order(store: Store, label: &str) {
    let sketches = drawn(store, label);
    let session = sketches.session().into_owned();

    let cyclic = unordered(&session, 1, &OVERLAPPING);
    assert!(matches!(cyclic, Ok(Outcome::CyclicStages(_))), "{cyclic:?}");
    assert_unchanged(&sketches);

    let (committed, looked) = ordered(&session, 2, &OVERLAPPING);
    let Ok(Outcome::Committed(receipt)) = &committed else {
        panic!("the ordered batch commits: {committed:?}");
    };
    assert_eq!(receipt.stage_count(), OVERLAPPING.len());
    let looked = looked.expect("the batch authors a look");
    assert_eq!(receipt.result(&looked).unwrap(), &Found::Unsolved);
    assert_committed(&sketches);
    drop((committed, session));

    let sketches = sketches.reopen();
    assert_committed(&sketches);
    let session = sketches.session().into_owned();
    let (replayed, _) = ordered(&session, 2, &OVERLAPPING);
    assert!(
        matches!(
            replayed,
            Ok(Outcome::AlreadyCommitted(_) | Outcome::RecoveredCommitted(_))
        ),
        "{replayed:?}"
    );
    let (drifted, _) = ordered(&session, 2, &OVERLAPPING[..2]);
    assert!(
        matches!(drifted, Ok(Outcome::IdempotencyIntentDrift)),
        "{drifted:?}"
    );
    assert_committed(&sketches);
}

#[test]
fn an_owned_session_commits_overlapping_stages_once_in_memory() {
    commits_once_in_order(Store::Memory, "ordered-memory");
}

#[test]
fn an_owned_session_commits_overlapping_stages_once_across_directory_reopen() {
    commits_once_in_order(Store::Directory, "ordered-directory");
}

#[test]
fn a_refused_later_stage_publishes_none_of_an_ordered_batch() {
    let sketches = drawn(Store::Memory, "ordered-refused");
    let session = sketches.session().into_owned();

    let absent = Stage::Rename("square", "cube");
    let (refused, _) = ordered(&session, 1, &[LINE_TO_ARC, CIRCLE_TO_ELLIPSE, absent]);
    assert!(
        matches!(refused, Ok(Outcome::StageExecutionDenied(_))),
        "{refused:?}"
    );
    assert_unchanged(&sketches);

    // Order does not let a stage rewrite the record an earlier one wrote.
    let rewriting = Stage::Rename("arc", "bezier");
    let (refused, _) = ordered(&session, 2, &[LINE_TO_ARC, rewriting]);
    assert!(
        matches!(refused, Ok(Outcome::Uncommitted(_))),
        "{refused:?}"
    );
    assert_unchanged(&sketches);
}
