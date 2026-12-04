//! Plain, refused and coupled edits across actual branch settlement and reopen.
mod crash;

use super::settlement_publication_court::accepted_output_payloads;
use super::sizing::{Widen, WidenAndMeasure};
use super::*;
use serde_json::{json, Value};
use worth_query_host::facade::{
    application_entry::WorthQueryEditEnvelopeOutcome,
    branches::{BranchName, PreviewOutcome},
};

pub(crate) fn journey(
    path: &Path,
    width: u64,
    probes: usize,
    close_before_crash: bool,
) -> Vec<Value> {
    let (retained, mut trace) = if probes == 0 {
        let (_workshop, retained, trace) =
            publish_before_reopen(path, width, probes, close_before_crash);
        (retained, trace)
    } else {
        crash::kill_after_commit(path, width, probes, close_before_crash)
    };
    let reopened = open(path, probes);
    let session = reopened.session();
    assert_eq!(part(&session, 2).width, width);
    assert_eq!(footprint(&session, 2), Some(width * program::DEPTH));
    let recovered = accepted_output_payloads(&reopened);
    assert_eq!(recovered, retained);
    trace.push(state("Reopen", false, close_before_crash, recovered.len()));
    if !close_before_crash {
        branch_journey(&reopened, &session, width + 10, recovered.len(), &mut trace);
    }
    drop(session);
    reopened.close();
    trace
}

fn open(path: &Path, probes: usize) -> Workshop {
    let clock = WorthQueryAdmissionClock::system();
    let home = program::open_with_material_probes(Some(path), &clock, probes);
    Workshop { home, clock }
}

fn publish_before_reopen(
    path: &Path,
    width: u64,
    probes: usize,
    close_before_crash: bool,
) -> (Workshop, Vec<Vec<u8>>, Vec<Value>) {
    let workshop = open(path, probes);
    let session = workshop.session();
    let mut trace = vec![state("Init", false, false, 0)];
    if close_before_crash {
        branch_journey(&workshop, &session, width, 0, &mut trace);
    }
    let retained = publish_coupled_output(&workshop, &session, width, probes);
    trace.push(state("Accepted", false, close_before_crash, retained.len()));
    drop(session);
    (workshop, retained, trace)
}

fn publish_coupled_output(
    workshop: &Workshop,
    session: &Session<'_>,
    width: u64,
    probes: usize,
) -> Vec<Vec<u8>> {
    let outcome = session
        .batch()
        .ordered()
        .run(1_u64, |draft| {
            draft.push_stage::<program::FootprintGraph, _>(WidenAndMeasure { part: 2, width });
            Ok::<(), std::convert::Infallible>(())
        })
        .map(Result::unwrap)
        .expect("the coupled edit publishes");
    assert!(matches!(
        outcome,
        WorthQueryEditEnvelopeOutcome::Committed(_)
    ));
    assert_eq!(footprint(session, 2), Some(width * program::DEPTH));
    let retained = accepted_output_payloads(workshop);
    assert_eq!(retained.len(), 1);
    if probes != 0 {
        assert!(retained[0].len() > 8 * 1024 * 1024);
    }
    retained
}

fn branch_journey(
    workshop: &Workshop,
    session: &Session<'_>,
    width: u64,
    retained: usize,
    trace: &mut Vec<Value>,
) {
    let catalog = session.branches();
    let root = session.branch();
    let at = catalog.observe(root).unwrap().revision();
    let side = catalog
        .create_branch(root, &BranchName::new("trial").unwrap(), at)
        .unwrap()
        .branch();
    let editor = session.clone().on_branch(side);
    let args = Widen { part: 2, width };
    editor.run_with_key(args, &1_u64).unwrap();
    let open = catalog.has_open_obligations(side).unwrap();
    assert!(!open);
    trace.push(state("Plain", open, false, retained));

    let refused = editor.run_with_key(
        Widen {
            part: 2,
            width: width + 1,
        },
        &1_u64,
    );
    assert!(refused.is_err(), "{refused:?}");
    assert_eq!(part(&editor, 2).width, width);
    let open = catalog.has_open_obligations(side).unwrap();
    assert!(!open);
    trace.push(state("Refused", open, false, retained));
    assert!(matches!(
        catalog.preview_merge(root, side),
        Ok(PreviewOutcome::Preview(_))
    ));
    trace.push(state(
        "Admit",
        catalog.has_open_obligations(side).unwrap(),
        false,
        retained,
    ));

    drop(editor);
    let closed = workshop.home.close_branch(side).unwrap();
    assert!(closed.is_complete());
    trace.push(state("Close", false, closed.is_complete(), retained));
}

fn state(took: &str, fenced: bool, closed: bool, retained: usize) -> Value {
    json!({ "took": took, "fenced": fenced, "closed": closed, "retained": retained, "staged": {"#set": []} })
}

#[test]
fn a_memory_home_releases_the_plain_run_lease_on_its_branch() {
    let workshop = Workshop::open(None);
    let session = workshop.session();
    let mut trace = Vec::new();
    branch_journey(&workshop, &session, 6, 0, &mut trace);
    assert!(workshop.home.storage().media_counter_observer().is_none());
    drop(session);
    workshop.close();
}
