//! Required outputs discovered inside an ordered, caller-keyed batch.
use super::{assert_head_moved, assert_original_receipt, assert_state, head, Outcome};
use crate::host::coupled_work_ledger::{
    close, local_principal, open, publish, schema::Schema, seed_publications, Producer, Program,
    Root, SetInput, INHERITING, OVERRIDING, SHARED,
};
use std::{
    convert::Infallible,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
};
use worth_query_host::{
    facade::{
        admission::authenticated_principal::WorthQueryAdmissionClock,
        primary_graph::WorthQueryRecoveredApplicationCommitReceipt, ExpectedHeadToken,
        OperationWorkLedger, WorthQueryHomeOpenDisposition,
    },
    Session,
};

const KEY: u64 = 2;

#[test]
fn a_discovered_required_output_publishes_atomically_for_the_inheriting_owner() {
    let clock = WorthQueryAdmissionClock::system();
    let home = open(None, &clock);
    seed_publications(&home, &clock);
    let session = home.local_session(local_principal(), &clock).unwrap();
    let before = head(&session);

    let (outcome, ledger, _) = refresh(&session, KEY, before.expected_head(), 12);
    let Outcome::Committed(committed) = outcome else {
        panic!("the prefix and the discovered required output must commit: {outcome:?}");
    };
    let after = head(&session);
    assert_eq!(after.generation(), before.generation() + 1);
    assert_eq!(committed.receipt().head_token(), after.expected_head());
    assert_eq!(ledger.producer_evals::<Producer>(), 1);
    assert_state(&session, after, [12, 101]);
}

#[test]
fn the_same_key_recovers_the_discovered_batch_live_and_after_directory_reopen() {
    let directory = worth_harness::tooling::fixture_path::unique_path("discovered-output-reopen");
    let clock = WorthQueryAdmissionClock::system();
    let home = open(Some(&directory), &clock);
    seed_publications(&home, &clock);
    let (wire, recovered) = {
        let session = home.local_session(local_principal(), &clock).unwrap();
        let wire = head(&session).expected_head().to_opaque_string().unwrap();
        let (outcome, _, _) = refresh(&session, KEY, decode(&wire), 12);
        let Outcome::Committed(committed) = outcome else {
            panic!("the original Directory batch must commit: {outcome:?}");
        };
        assert!(matches!(
            publish(session.batch(), 3, (SHARED, Some(13)), None),
            Outcome::Committed(_)
        ));
        let recovered = replay(&session, &wire);
        assert_original_receipt(&recovered, committed.receipt());
        assert_eq!(
            recovered.head_token(),
            Some(committed.receipt().head_token())
        );
        (wire, recovered)
    };
    close(home);

    let home = open(Some(&directory), &clock);
    assert_eq!(
        home.open_disposition(),
        WorthQueryHomeOpenDisposition::Opened
    );
    {
        let session = home.local_session(local_principal(), &clock).unwrap();
        assert_eq!(replay(&session, &wire), recovered);
    }
    close(home);
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn changing_the_upfront_payload_refuses_the_committed_key_before_discovery() {
    let clock = WorthQueryAdmissionClock::system();
    let home = open(None, &clock);
    seed_publications(&home, &clock);
    let session = home.local_session(local_principal(), &clock).unwrap();
    let initial = head(&session).expected_head();
    assert!(matches!(
        refresh(&session, KEY, initial, 12).0,
        Outcome::Committed(_)
    ));

    let before = head(&session);
    let (outcome, ledger, discovered) = refresh(&session, KEY, initial, 13);
    assert!(
        matches!(outcome, Outcome::IdempotencyIntentDrift),
        "{outcome:?}"
    );
    assert_eq!(discovered, 0);
    assert_eq!(ledger.producer_evals::<Producer>(), 0);
    assert_state(&session, before, [12, 101]);
}

#[test]
fn a_stale_wire_head_refuses_before_discovery_and_leaves_the_fresh_key_available() {
    let directory = worth_harness::tooling::fixture_path::unique_path("discovered-output-cas");
    let clock = WorthQueryAdmissionClock::system();
    let home = open(Some(&directory), &clock);
    {
        let session = home.local_session(local_principal(), &clock).unwrap();
        let stale = head(&session).expected_head().to_opaque_string().unwrap();
        seed_publications(&home, &clock);
        let before = head(&session);

        let (outcome, ledger, discovered) = refresh(&session, KEY, decode(&stale), 12);
        assert_head_moved(outcome);
        assert_eq!(discovered, 0);
        assert_eq!(ledger.producer_evals::<Producer>(), 0);
        assert_state(&session, before, [11, 101]);

        let current = before.expected_head().to_opaque_string().unwrap();
        let (outcome, ledger, _) = refresh(&session, KEY, decode(&current), 12);
        assert!(matches!(outcome, Outcome::Committed(_)), "{outcome:?}");
        let after = head(&session);
        assert_eq!(after.generation(), before.generation() + 1);
        assert_eq!(ledger.producer_evals::<Producer>(), 1);
        assert_state(&session, after, [12, 101]);
    }
    close(home);
    std::fs::remove_dir_all(directory).unwrap();
}

fn refresh(
    session: &Session<'_, Program>,
    key: u64,
    expected: ExpectedHeadToken,
    value: u64,
) -> (Outcome, OperationWorkLedger<Schema>, usize) {
    let discovery_calls = Arc::new(AtomicUsize::new(0));
    let observed = Arc::clone(&discovery_calls);
    let (outcome, ledger) = session.with_work_ledger().record(|session| {
        session
            .batch()
            .ordered()
            .at_head(expected)
            .run(key, |batch| {
                // The prefix changes the shared input. Its own demand is for the
                // overriding owner, whose producer inputs have not changed.
                batch.push_stage::<Root, _>(SetInput {
                    input: SHARED,
                    value: Some(value),
                    owner: OVERRIDING,
                });
                batch.discover_stages_with_output_graph::<Root, _>(move |_, _, ordinal| {
                    observed.fetch_add(1, Ordering::Relaxed);
                    Ok((ordinal == 1).then_some((
                        SetInput {
                            input: SHARED,
                            value: None,
                            owner: INHERITING,
                        },
                        key + 10,
                    )))
                });
                Ok::<(), Infallible>(())
            })
            .unwrap()
            .unwrap()
    });
    (outcome, ledger, discovery_calls.load(Ordering::Relaxed))
}

fn decode(wire: &str) -> ExpectedHeadToken {
    ExpectedHeadToken::parse_opaque_string(wire).unwrap()
}

fn replay(
    session: &Session<'_, Program>,
    wire: &str,
) -> WorthQueryRecoveredApplicationCommitReceipt {
    let before = head(session);
    let (outcome, ledger, discovered) = refresh(session, KEY, decode(wire), 12);
    let Outcome::RecoveredCommitted(recovered) = outcome else {
        panic!("the original keyed batch must recover: {outcome:?}");
    };
    assert_ne!(recovered.head_token(), Some(before.expected_head()));
    assert_eq!(discovered, 0);
    assert_eq!(ledger.producer_evals::<Producer>(), 0);
    assert_state(session, before, [13, 101]);
    recovered
}
