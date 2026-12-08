use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use super::{
    serving_tests::{initialize, placement},
    ShutdownFenceDenial, ShutdownFlushPolicy,
};
use crate::physical_runtime::{
    AdmittedPhysicalRecordFormat, OrderedJournalBundleFailure, OrderedJournalFollower,
    OrderedJournalFollowerFate, OrderedJournalFollowerRefusal, OrderedJournalLead,
    OrderedJournalPublication, OrderedJournalStagedFate, PhysicalMutationDeadline,
    PhysicalMutationIdempotencyIssuanceDenial, PhysicalRecordFormatDeclaration,
};
use worth_store_ordered_journal::facade::OrderedJournalName;

fn deadline() -> PhysicalMutationDeadline {
    PhysicalMutationDeadline::after_milliseconds(30_000).unwrap()
}

fn publication(position: u64) -> OrderedJournalPublication {
    let placement = placement(AdmittedPhysicalRecordFormat::admit(
        PhysicalRecordFormatDeclaration::builder().admit().unwrap(),
    ));
    OrderedJournalPublication::new(position, vec![42; 16], placement, deadline())
}

struct UnusedFollower;

impl OrderedJournalFollower for UnusedFollower {
    fn follow(
        &self,
        _: &OrderedJournalLead,
    ) -> Result<Vec<(OrderedJournalName, Vec<u8>)>, OrderedJournalFollowerRefusal> {
        panic!("shutdown must refuse before invoking the follower");
    }

    fn settle(&self, _: OrderedJournalFollowerFate) {
        panic!("an unused follower has nothing to settle");
    }
}

fn assert_shutdown_refusal(
    result: Result<crate::physical_runtime::OrderedJournalPublished, OrderedJournalBundleFailure>,
) {
    assert!(matches!(
        result,
        Err(OrderedJournalBundleFailure::Idempotency(
            PhysicalMutationIdempotencyIssuanceDenial::Shutdown(ShutdownFenceDenial::ShuttingDown)
        ))
    ));
}

#[test]
fn shutdown_refuses_led_publication_before_touching_the_stage_or_follower() {
    let root = tempfile::tempdir().unwrap();
    let serving = initialize(root.path());
    let journal = OrderedJournalName::relational_canonical_commits();
    let ticket = serving
        .canonical_commits()
        .unwrap()
        .stage(publication(1))
        .unwrap();
    let _follower = serving.scope_journal_follower(journal, Arc::new(UnusedFollower));

    serving.begin_shutdown();
    assert_shutdown_refusal(serving.publish_led(journal, publication(2), (0, [0; 32]), None));
    assert_eq!(ticket.fate(), OrderedJournalStagedFate::Staged);
    assert_eq!(serving.staged_journal_entries(), 1);
    serving
        .finish_shutdown(ShutdownFlushPolicy::ImmediateFenceClose)
        .unwrap();
}

#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "category: ordered-journal unit test; purpose: fence a queued publication while its writer remains held; lexical counts: std::thread::scope=1, std::thread::Scope::spawn=1"
)]
fn shutdown_releases_an_admitted_publication_waiting_for_the_home_writer() {
    let root = tempfile::tempdir().unwrap();
    let serving = initialize(root.path());
    let journal = OrderedJournalName::relational_canonical_commits();

    std::thread::scope(|scope| {
        serving
            .excluding_home_journal_writers(deadline(), None, || {
                let (send, receive) = mpsc::channel();
                let serving = &serving;
                scope.spawn(move || {
                    let result = serving.publish_led(journal, publication(1), (0, [0; 32]), None);
                    send.send(result).unwrap();
                });
                let limit = Instant::now() + Duration::from_secs(5);
                while !serving.has_waiting_home_journal_writer() {
                    assert!(
                        Instant::now() < limit,
                        "the publication must queue behind the writer"
                    );
                    std::thread::yield_now();
                }

                serving.begin_shutdown();
                let refusal = receive
                    .recv_timeout(Duration::from_secs(2))
                    .expect("shutdown must wake the publisher while the writer is still held");
                assert_shutdown_refusal(refusal);
            })
            .unwrap();
    });
    serving
        .finish_shutdown(ShutdownFlushPolicy::ImmediateFenceClose)
        .unwrap();
}

#[test]
fn shutdown_flushes_the_direct_callers_stage_and_owned_abort_observes_close() {
    let root = tempfile::tempdir().unwrap();
    let serving = initialize(root.path());
    let ticket = serving
        .canonical_commits()
        .unwrap()
        .stage(publication(1))
        .unwrap();

    serving
        .finish_shutdown(ShutdownFlushPolicy::FlushAndClose)
        .unwrap();
    assert!(matches!(
        ticket.fate(),
        OrderedJournalStagedFate::Committed(_)
    ));
    let outcome = serving.abort();
    assert_eq!(
        outcome.prior_shutdown_policy(),
        Some(ShutdownFlushPolicy::FlushAndClose)
    );
    assert!(outcome.durability_closeout().recovery_handoff().is_some());
}

#[test]
fn owned_close_observes_immediate_shutdown() {
    let root = tempfile::tempdir().unwrap();
    let serving = initialize(root.path());

    serving
        .finish_shutdown(ShutdownFlushPolicy::ImmediateFenceClose)
        .unwrap();
    let outcome = serving.close();
    assert_eq!(
        outcome.prior_shutdown_policy(),
        Some(ShutdownFlushPolicy::ImmediateFenceClose)
    );
    assert!(outcome.durability_closeout().recovery_handoff().is_none());
}
