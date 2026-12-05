//! A WAL commit settles its physical work with the Signal owner without a
//! worker round trip: the frames and the barrier each cost one admission
//! handed to the worker, their settlements travel the settlement lane, and
//! every later Signal command observes those settlements applied.
use crate::cost::wal_group_commit::{open_store, publish};
use worth_proof::NonEmpty;
use worth_store::physical_runtime::certification::CertificationDurableMutationInput;
use worth_store::physical_runtime::{
    OrderedJournalPublication, PhysicalManifestCapacityTransition, PhysicalMutationDeadline,
    PhysicalMutationIdempotencyMaterial, PhysicalSignalObservation,
    PhysicalSignalSettlementOutcome, RecordAppendBatch, ServingPhysicalRuntime,
};
use worth_store_ordered_journal::facade::OrderedJournalName;

/// Groups of one, three and two members: every member appends its own WAL
/// frame and each group ends with one durability barrier.
const GROUPS: [u8; 3] = [1, 3, 2];

#[test]
fn wal_commits_hand_the_signal_worker_only_their_admissions() {
    let dir = tempfile::tempdir().unwrap();
    let serving = open_store(dir.path());
    commit_group(&serving, 0, 1);
    let before = observe(&serving);
    let commands_before = serving.certification_physical_signal_route_commands();
    for (index, members) in GROUPS.into_iter().enumerate() {
        commit_group(&serving, 1 + index as u8, members);
    }
    let commands = serving.certification_physical_signal_route_commands() - commands_before;
    let after = observe(&serving);
    let admissions = after.request_admission_count() - before.request_admission_count();
    let frames_and_barriers: u64 = GROUPS.iter().map(|members| u64::from(*members) + 1).sum();
    assert_eq!(
        admissions, frames_and_barriers,
        "each WAL frame and each group barrier is admitted once"
    );
    assert_eq!(
        commands, admissions,
        "settlements must not cost the committing thread a Signal worker round trip"
    );
    assert_settled_like(before, after);
    let _closed = serving.close();
}

#[test]
fn posted_wal_settlements_commit_their_derived_completions() {
    let dir = tempfile::tempdir().unwrap();
    let serving = open_store(dir.path());
    for (index, members) in GROUPS.into_iter().enumerate() {
        commit_group(&serving, index as u8, members);
    }
    let observer = serving.physical_work_observer();
    let records = observer.causal().records();
    let latest = records.last().expect("the commits executed physical work");
    assert_eq!(
        latest.derived_completion(),
        None,
        "the last barrier's posted outcome is harvested by the next execution"
    );
    assert!(
        records[..records.len() - 1]
            .iter()
            .all(|record| record.derived_completion()
                == Some(PhysicalSignalSettlementOutcome::Committed)),
        "every earlier frame and barrier settled as a committed Signal completion"
    );
    commit_group(&serving, GROUPS.len() as u8, 1);
    let harvested = observer
        .causal()
        .records()
        .into_iter()
        .find(|record| record.identity() == latest.identity())
        .and_then(|record| record.derived_completion());
    assert_eq!(harvested, Some(PhysicalSignalSettlementOutcome::Committed));
    let _closed = serving.close();
}

#[test]
fn a_refused_wal_member_posts_nothing_and_leaves_signal_settled() {
    let dir = tempfile::tempdir().unwrap();
    let serving = open_store(dir.path());
    publish(&serving, 0, 1);
    let before = observe(&serving);
    let commands_before = serving.certification_physical_signal_route_commands();
    serving.certification_fail_next_wal_member_before_effect();
    let mut bundle = serving.ordered_journal_bundle();
    bundle
        .stage(
            OrderedJournalName::new("court.writer-0").unwrap(),
            OrderedJournalPublication::new(
                2,
                super::payload(2, 96),
                super::placement(),
                PhysicalMutationDeadline::after_milliseconds(30_000).unwrap(),
            ),
        )
        .unwrap();
    assert!(
        bundle.publish_after_writer().is_err(),
        "the refused member's commit is not acknowledged"
    );
    let commands = serving.certification_physical_signal_route_commands() - commands_before;
    let after = observe(&serving);
    let admissions = after.request_admission_count() - before.request_admission_count();
    assert_eq!(commands, admissions);
    assert_settled_like(before, after);
    let _closed = serving.close();
}

fn commit_group(serving: &ServingPhysicalRuntime, group: u8, members: u8) {
    let inputs = (0..members)
        .map(|member| {
            CertificationDurableMutationInput::new(
                PhysicalMutationIdempotencyMaterial::new([group.wrapping_mul(16) + member; 32]),
                RecordAppendBatch::try_from_iter([[group ^ member; 96].as_slice()]).unwrap(),
            )
        })
        .collect::<Vec<_>>();
    let inputs = NonEmpty::try_from_vec(inputs).unwrap_or_else(|_| panic!("a group has members"));
    let (_basis, durable) = serving.certification_prepare_wal_durable_group(
        super::placement(),
        PhysicalManifestCapacityTransition::PreserveCurrent,
        inputs,
    );
    assert_eq!(durable.len(), usize::from(members));
}

fn observe(serving: &ServingPhysicalRuntime) -> PhysicalSignalObservation {
    serving
        .physical_signal_observation()
        .expect("the physical Signal owner is available")
}

/// Every published reading except the admission tally matches the settled
/// baseline: no request is left in flight or holding locality.
fn assert_settled_like(before: PhysicalSignalObservation, after: PhysicalSignalObservation) {
    assert_eq!(after.profile(), before.profile());
    assert_eq!(
        after.active_in_flight_count(),
        before.active_in_flight_count()
    );
    assert_eq!(
        after.active_locality_count(),
        before.active_locality_count()
    );
    assert_eq!(
        after.active_graph_node_count(),
        before.active_graph_node_count()
    );
    assert_eq!(
        after.aspect_invalidation_count(),
        before.aspect_invalidation_count()
    );
    assert_eq!(after.clock(), before.clock());
}
