//! Coupled outputs report exactly the producer evaluations an authored batch causes.
mod crash_reopen;
mod direct_input;
mod expected_head;
mod gesture;
mod operations;
mod program;
mod receipt_continuity;
mod redo_after_abort;
mod schema;

use self::{operations::*, program::*, schema::ReadOutput};
use std::convert::Infallible;
use worth_query_host::{
    facade::{
        admission::authenticated_principal::WorthQueryAdmissionClock,
        application_entry::{WorthQueryEditEnvelopeExecutionDenial, WorthQueryEditEnvelopeOutcome},
        SessionBatch, WorthQueryHomeCloseOptions,
    },
    Home, Session,
};

#[test]
fn coupled_batches_count_only_owners_with_changed_inputs() {
    let clock = WorthQueryAdmissionClock::system();
    let home = open(None, &clock);
    seed_publications(&home, &clock);
    assert_changes(&home, &clock);
}

#[test]
fn coupled_producer_counts_follow_input_changes_after_cold_reopen() {
    let directory = worth_harness::tooling::fixture_path::unique_path("coupled-ledger-reopen");
    let clock = WorthQueryAdmissionClock::system();
    let home = open(Some(&directory), &clock);
    seed_publications(&home, &clock);
    close(home);

    let home = open(Some(&directory), &clock);
    let session = home.local_session(local_principal(), &clock).unwrap();
    let (outcome, ledger) = session
        .with_work_ledger()
        .record(|session| publish(session.batch(), 1, (SHARED, Some(11)), Some(101)));
    assert!(
        matches!(
            outcome,
            WorthQueryEditEnvelopeOutcome::RecoveredCommitted(_)
        ),
        "{outcome:?}"
    );
    assert_eq!(ledger.producer_evals::<Producer>(), 0);
    drop(session);

    assert_changes(&home, &clock);
    close(home);
    std::fs::remove_dir_all(directory).unwrap();
}

fn close(home: Home<Program>) {
    use worth_query_host::facade::WorthQueryHomeClosePolicyRefused;
    home.close_with(WorthQueryHomeCloseOptions::DEFAULT)
        .unwrap_or_else(|denial| match &denial {
            WorthQueryHomeClosePolicyRefused::Close(refusal) => {
                panic!(
                    "the Home closes: {denial:?}, query cause: {:?}",
                    refusal.query_denial()
                );
            }
            _ => panic!("the Home closes: {denial:?}"),
        })
        .reclaim();
}

fn seed_publications(home: &Home<Program>, clock: &WorthQueryAdmissionClock) {
    let session = home.local_session(local_principal(), clock).unwrap();
    let outcome = publish(session.batch(), 1, (SHARED, Some(11)), Some(101));
    assert!(
        matches!(outcome, WorthQueryEditEnvelopeOutcome::Committed(_)),
        "{outcome:?}"
    );
    assert_eq!(outputs(&session), [11, 101]);
}

fn assert_changes(home: &Home<Program>, clock: &WorthQueryAdmissionClock) {
    for (key, input, override_value, count, expected) in [
        (2, (SHARED, Some(12)), None, 1, [12, 101]),
        (3, (SHARED, Some(13)), Some(103), 2, [13, 103]),
        (4, (UNRELATED, Some(1001)), None, 0, [13, 103]),
    ] {
        let session = home.local_session(local_principal(), clock).unwrap();
        let (outcome, ledger) = session
            .with_work_ledger()
            .record(|session| publish(session.batch(), key, input, override_value));
        assert!(
            matches!(outcome, WorthQueryEditEnvelopeOutcome::Committed(_)),
            "{outcome:?}"
        );
        assert_eq!(outputs(&session), expected);
        assert_eq!(ledger.producer_evals::<Producer>(), count, "batch {key}");
    }
}

fn publish(
    batch: SessionBatch<'_, '_, schema::Schema, Program>,
    key: u64,
    input: (u64, Option<u64>),
    override_value: Option<u64>,
) -> WorthQueryEditEnvelopeOutcome {
    try_publish(batch, key, input, override_value).unwrap()
}

fn try_publish(
    batch: SessionBatch<'_, '_, schema::Schema, Program>,
    key: u64,
    (input, value): (u64, Option<u64>),
    override_value: Option<u64>,
) -> Result<WorthQueryEditEnvelopeOutcome, WorthQueryEditEnvelopeExecutionDenial> {
    batch
        .ordered()
        .run(key, |batch| {
            batch.push_stage::<Root, _>(SetInput {
                input,
                value,
                owner: INHERITING,
            });
            batch.push_stage::<Root, _>(SetInput {
                input: OVERRIDE,
                value: override_value,
                owner: OVERRIDING,
            });
            Ok::<(), Infallible>(())
        })
        .map(|authored| authored.unwrap())
}

fn outputs(session: &Session<'_, Program>) -> [u64; 2] {
    [INHERITING, OVERRIDING].map(|owner| {
        let rows = session.query(ReadOutput { owner }).unwrap();
        let [row] = rows.as_slice() else {
            panic!("expected one published value for owner {owner}");
        };
        row.value
    })
}
