//! A later generator shrink retires a child reached through an earlier stage.
mod topology;

use super::*;
use topology::{ChildGraph, ParentGraph, Shrink};
use worth_query_host::facade::historical_cursor::{
    CancellationSource, ExecutionRequest, SerialMemoryBudget, SerialRequest,
};

type App = installation::WorthQueryProgramApplicationRuntime<Schema, Shrink>;

fn edit(
    app: &App,
    nonce: u64,
    parent: Option<u64>,
    child: Option<(&str, u64)>,
) -> Result<WorthQueryEditEnvelopeOutcome, WorthQueryEditEnvelopeExecutionDenial> {
    let (scope, principal) = world::authenticate(app);
    let request = app.runtime().request(&principal, &scope);
    let mut envelope = request
        .edit_envelope()
        .ordered()
        .idempotency(nonce)
        .runtime_stages(app);
    if let Some(width) = parent {
        envelope.push_stage::<ParentGraph, _>(source_control::Control {
            key: "root".into(),
            width,
        });
    }
    if let Some((key, width)) = child {
        envelope.push_stage::<ChildGraph, _>(source_control::Control {
            key: key.into(),
            width,
        });
    }
    let funding = SerialRequest::from_memory(
        SerialMemoryBudget::new(Some(256 * 1024 * 1024)),
        CancellationSource::new().token(),
        None,
    );
    envelope.execute_performed(ExecutionRequest::serial(&funding))
}

fn committed(
    outcome: Result<WorthQueryEditEnvelopeOutcome, WorthQueryEditEnvelopeExecutionDenial>,
) {
    assert!(
        matches!(outcome, Ok(WorthQueryEditEnvelopeOutcome::Committed(_))),
        "{outcome:?}"
    );
}

const LIVE: [&str; 8] = [
    "root", "root.0", "root.0.0", "root.0.1", "root.1", "root.1.0", "root.1.1", "root.1.2",
];
const RETIRED: [&str; 5] = ["root.0.2", "root.2", "root.2.0", "root.2.1", "root.2.2"];

fn current(app: &App, keys: &[&str]) -> Vec<(query::Row, realization_read::Realized)> {
    let (scope, principal) = world::authenticate(app);
    let request = app.runtime().request(&principal, &scope);
    keys.iter()
        .map(|&key| {
            let row = request.query(Read(key.into())).execute().unwrap().rows()[0].clone();
            let output = request
                .query(realization_read::ReadRealization(key.into()))
                .execute()
                .unwrap()
                .rows()[0]
                .clone();
            (row, output)
        })
        .collect()
}

fn shrink(app: &App, atomic: bool) -> Vec<(String, String, u64, u64, u64)> {
    committed(edit(app, 1, Some(3), None));
    let before = current(app, &LIVE);
    assert_eq!(current(app, &RETIRED).len(), RETIRED.len());
    if atomic {
        committed(edit(app, 2, Some(2), Some(("root.0", 2))));
    } else {
        committed(edit(app, 2, Some(2), None));
        committed(edit(app, 3, None, Some(("root.0", 2))));
    }
    let (scope, principal) = world::authenticate(app);
    settlement::assert_absent(&app.runtime().request(&principal, &scope), &RETIRED);
    let after = current(app, &LIVE);
    for ((old_row, old_output), (row, output)) in before.iter().zip(&after) {
        assert_eq!(row.native_id, old_row.native_id);
        assert_eq!(output.native_id, old_output.native_id);
    }
    after
        .into_iter()
        .map(|(row, output)| {
            (
                row.key,
                row.generated_by,
                row.width,
                row.value,
                output.value,
            )
        })
        .collect()
}

fn memory() -> App {
    world::open_memory_program_with_sources::<Shrink>(0, Arc::default(), Fault::None, 3, false, &[])
}

#[test]
fn atomic_generator_shrink_matches_separate_commits_in_memory() {
    let separate = shrink(&memory(), false);
    assert_eq!(shrink(&memory(), true), separate);
}

#[test]
fn atomic_generator_shrink_refuses_to_drop_a_live_child_selection() {
    let app = memory();
    committed(edit(&app, 1, Some(3), None));
    let before = current(&app, &LIVE);
    let outcome = edit(&app, 2, Some(2), Some(("root.1", 2))).unwrap();
    let WorthQueryEditEnvelopeOutcome::Uncommitted(WorthQueryApplicationUncommitted::Denied(
        denial,
    )) = outcome
    else {
        panic!("the dropped child is still live: {outcome:?}");
    };
    let cause = denial.coupled_producer_denial().expect("wave refusal");
    assert!(
        matches!(
            cause.kind(),
            WorthQueryOutputDemandDenialKind::SupersededSelectionDropped { .. }
        ),
        "{cause:?}"
    );
    assert_eq!(current(&app, &LIVE), before);
}

#[test]
fn atomic_generator_shrink_matches_separate_commits_in_directory() {
    let open =
        || world::try_install_program::<Shrink>(0, Arc::default(), Fault::None, 3, false).unwrap();
    let separate = shrink(&open(), false);
    assert_eq!(shrink(&open(), true), separate);
}
