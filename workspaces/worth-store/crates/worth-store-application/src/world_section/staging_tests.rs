//! A staged subject whose carrying WAL member was proven to have had no
//! effect is withdrawn: World's pre-effect refusal must not retain its open.
use super::withdraw_ticket;
use worth_execution::{CancellationSource, ExecutionRequest, SerialMemoryBudget, SerialRequest};
use worth_store::physical_runtime::production::PhysicalMutationCheckpoint;
use worth_store::physical_runtime::*;
use worth_store_ordered_journal::facade::OrderedJournalName;

#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "category: coordinated storage-owner unit-test harness; purpose: a staged World subject whose carrying member was proven to have had no effect is withdrawn; source: worth-store-application::world_section::staging::tests::a_ticket_whose_member_proved_no_effect_is_withdrawn; lexical counts: std::thread::spawn=0, std::thread::scope=1, std::thread::Scope::spawn=1, available_parallelism=0; a pause gate and the scope join bound the flushing thread"
)]
fn a_ticket_whose_member_proved_no_effect_is_withdrawn() {
    let directory = tempfile::tempdir().unwrap();
    let serving = crate::open::physical_admission::open(
        directory.path(),
        crate::open::physical_admission::PhysicalOpening::production(),
    )
    .unwrap()
    .serving;
    serving.set_journal_coalescing(true);
    let journal = serving
        .ordered_journal(OrderedJournalName::new("world.branches").unwrap())
        .unwrap();
    let ticket = journal
        .stage(OrderedJournalPublication::new(
            journal.next_staged_position().unwrap(),
            b"staged-world-open".to_vec(),
            crate::open::physical_admission::placement(),
            PhysicalMutationDeadline::after_milliseconds(120_000).unwrap(),
        ))
        .unwrap();

    // The member carrying the staged subject is cancelled at the fixed
    // pre-effect seam, so the stage proves it had no effect.
    let source = CancellationSource::new();
    let original = SerialRequest::from_memory(SerialMemoryBudget::new(None), source.token(), None);
    let request = ExecutionRequest::serial(&original);
    let view = request
        .run_native_with_checkpoint(|context| context.retain_interruption_view(None))
        .unwrap()
        .0
        .unwrap();
    let gate = serving.pause_physical_mutation_at(PhysicalMutationCheckpoint::BeforeEffectCutover);
    let arrived = std::thread::scope(|scope| {
        let flushing =
            scope.spawn(|| serving.flush_staged_journal_entries(Some(std::sync::Arc::new(view))));
        let arrived = gate.await_arrival();
        source.cancel();
        gate.release();
        flushing.join().unwrap();
        arrived
    });
    assert!(arrived, "the member must reach the fixed pre-effect seam");
    assert_eq!(ticket.fate(), OrderedJournalStagedFate::ProvenNoEffect);
    assert_eq!(serving.staged_journal_entries(), 0);

    assert!(
        withdraw_ticket(&ticket, Some(&serving)),
        "nothing of a proven-no-effect subject is durable"
    );

    let committed = journal
        .stage(OrderedJournalPublication::new(
            journal.next_staged_position().unwrap(),
            b"committed-world-open".to_vec(),
            crate::open::physical_admission::placement(),
            PhysicalMutationDeadline::after_milliseconds(120_000).unwrap(),
        ))
        .unwrap();
    assert!(matches!(
        committed.settle(&serving),
        OrderedJournalStagedFate::Committed(_)
    ));
    assert!(
        !withdraw_ticket(&committed, Some(&serving)),
        "a durable subject is never withdrawn"
    );
}
