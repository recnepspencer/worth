//! A bundle of ordered-journal entries is one WAL member and one root step:
//! entries of three journals, including consecutive entries of one journal
//! chained inside the batch, commit together with one append, survive an
//! abandoned runtime, answer an exact retry from durable state without a
//! write, and a stale position on any one journal refuses the whole bundle
//! before any effect.
use sha2::{Digest, Sha256};
use worth_store::physical_runtime::{AdmittedRecordPlacementPolicy, OrderedJournalBundleDenial, OrderedJournalBundleFailure, OrderedJournalPublication, OrderedJournalPublicationFailure, OrderedJournalPublished, OrderedJournalResolution, PhysicalMutationDeadline, ServingPhysicalRuntime};
use worth_store_ordered_journal::facade::OrderedJournalName;
use worth_store_test_support::harness::physical_residency::{
    PhysicalResidencyStoreWorld, COURT_LEDGER,
};
use worth_store_testkit_recovery_runtime::production_entry::ordered_journals::canonical_journal_oracle::serve;
mod chained_heads;
mod staged_lead;

fn commits() -> OrderedJournalName {
    OrderedJournalName::relational_canonical_commits()
}
fn transitions() -> OrderedJournalName {
    OrderedJournalName::relational_branch_transitions()
}
fn ledger() -> OrderedJournalName {
    OrderedJournalName::new(COURT_LEDGER).unwrap()
}

/// Deterministic entry bytes, distinct per journal and position.
fn payload(journal: OrderedJournalName, position: u64) -> Vec<u8> {
    let seed = journal.as_str().len() as u8;
    (0..(64 + position as usize * 37))
        .map(|index| seed ^ (position as u8).rotate_left(2) ^ index as u8)
        .collect()
}

fn entry(
    journal: OrderedJournalName,
    position: u64,
    placement: AdmittedRecordPlacementPolicy,
) -> OrderedJournalPublication {
    OrderedJournalPublication::new(
        position,
        payload(journal, position),
        placement,
        PhysicalMutationDeadline::after_milliseconds(30_000).unwrap(),
    )
}

fn publish_one(serving: &ServingPhysicalRuntime, journal: OrderedJournalName, position: u64) {
    let placement = worth_store_testkit_recovery_runtime::production_entry::ordered_journals::canonical_journal_oracle::placement();
    let published = serving
        .ordered_journal(journal)
        .unwrap()
        .publish(entry(journal, position, placement))
        .unwrap_or_else(|failure| panic!("{journal:?} {position}: {failure:?}"));
    assert!(matches!(published, OrderedJournalPublished::Committed(_)));
}

fn bundle<'runtime>(
    serving: &'runtime ServingPhysicalRuntime,
    placement: AdmittedRecordPlacementPolicy,
    entries: &[(OrderedJournalName, u64)],
) -> worth_store::physical_runtime::OrderedJournalBundle<'runtime> {
    let mut bundle = serving.ordered_journal_bundle();
    for (journal, position) in entries {
        bundle
            .stage(*journal, entry(*journal, *position, placement))
            .unwrap_or_else(|denial| panic!("stage {journal:?} {position}: {denial:?}"));
    }
    bundle
}

/// `journal` holds exactly its own entries `1..=head`, each readable and
/// resolvable, with nothing at `head + 1`.
fn assert_holds(serving: &ServingPhysicalRuntime, journal: OrderedJournalName, head: u64) {
    let access = serving.ordered_journal(journal).unwrap();
    let observed = access.head().unwrap().map(|entry| entry.position());
    assert_eq!(observed, (head > 0).then_some(head), "{journal:?} head");
    for position in 1..=head {
        let read = access.read(position, 1 << 20).unwrap();
        assert!(
            read.bytes() == payload(journal, position),
            "{journal:?} {position}"
        );
        let digest: [u8; 32] = Sha256::digest(payload(journal, position)).into();
        assert!(matches!(
            access.resolve(position, digest).unwrap(),
            OrderedJournalResolution::Committed(found) if found.position() == position
        ));
    }
    let positions: Vec<_> = access
        .range_descending(u64::MAX, usize::MAX)
        .unwrap()
        .iter()
        .map(|entry| entry.position())
        .collect();
    assert_eq!(positions, (1..=head).rev().collect::<Vec<_>>());
}

/// Every media write the runtime attempted, of any role.
fn writes(serving: &ServingPhysicalRuntime) -> u64 {
    let snapshot = serving.media_counter_observer().snapshot();
    snapshot.append_attempts() + snapshot.positioned_write_attempts()
}

/// Physical mutations started and completed.
fn mutations(serving: &ServingPhysicalRuntime) -> (u64, u64) {
    let observed = serving.physical_mutation_observation();
    (observed.started(), observed.completed())
}

/// Three journals, one with three entries interleaved with the others in
/// staging order, commit as one append. An abandoned runtime recovers every
/// entry; each chained journal keeps publishing after recovery.
#[test]
fn a_bundle_of_three_journals_with_chained_entries_is_one_wal_member_that_recovers() {
    let world = PhysicalResidencyStoreWorld::initialize_for_recovery("journal-bundle")
        .expect("journal store");
    let serving = world.serving();
    publish_one(serving, commits(), 1);
    let staged = [
        (transitions(), 1),
        (commits(), 2),
        (transitions(), 2),
        (ledger(), 1),
        (transitions(), 3),
    ];
    let before = mutations(serving);
    let published = bundle(serving, world.placement(), &staged)
        .publish_after_writer()
        .expect("the bundle commits");
    let after = mutations(serving);
    assert_eq!(
        (after.0 - before.0, after.1 - before.1),
        (1, 1),
        "one physical mutation, so one WAL member, carries every entry"
    );
    assert!(published.achieved_durability().is_some());
    for ((journal, position), (name, receipt)) in staged.iter().zip(published.entries()) {
        assert_eq!(name, journal);
        assert!(
            matches!(receipt, OrderedJournalPublished::Committed(found) if found.position() == *position)
        );
    }
    assert_holds(serving, commits(), 2);
    assert_holds(serving, transitions(), 3);
    assert_holds(serving, ledger(), 1);

    let quiet = writes(serving);
    let retried = bundle(serving, world.placement(), &staged)
        .publish_after_writer()
        .expect("an exact retry answers from durable state");
    assert_eq!(writes(serving), quiet, "an exact retry writes nothing");
    assert_eq!(retried.achieved_durability(), None);
    assert!(retried
        .entries()
        .iter()
        .all(|(_, receipt)| matches!(receipt, OrderedJournalPublished::AlreadyCommitted(_))));

    let retained = world.retained_root();
    drop(world);
    let recovered = serve(retained.path(), "abandoned bundle runtime");
    assert_holds(&recovered, commits(), 2);
    assert_holds(&recovered, transitions(), 3);
    assert_holds(&recovered, ledger(), 1);
    publish_one(&recovered, transitions(), 4);
    publish_one(&recovered, ledger(), 2);
    assert_holds(&recovered, transitions(), 4);
    assert_holds(&recovered, ledger(), 2);
    let _ = recovered.close();
}

/// The caller planned every position from heads it read earlier; another
/// publisher then won one journal's next position. The whole bundle is
/// refused before any effect, so no journal moves, and the corrected retry
/// commits all three.
#[test]
fn a_stale_position_on_any_one_journal_refuses_the_whole_bundle_without_effect() {
    let world = PhysicalResidencyStoreWorld::initialize_for_recovery("journal-bundle-stale")
        .expect("journal store");
    let serving = world.serving();
    publish_one(serving, commits(), 1);
    publish_one(serving, transitions(), 1);
    let planned = [(commits(), 2), (transitions(), 2), (ledger(), 1)];
    let raced =
        serving
            .ordered_journal(transitions())
            .unwrap()
            .publish(OrderedJournalPublication::new(
                2,
                b"another publisher's entry".to_vec(),
                world.placement(),
                PhysicalMutationDeadline::after_milliseconds(30_000).unwrap(),
            ));
    assert!(matches!(raced, Ok(OrderedJournalPublished::Committed(_))));
    let quiet = writes(serving);
    let refused = bundle(serving, world.placement(), &planned)
        .publish_after_writer()
        .expect_err("one stale position refuses the bundle");
    assert!(refused.proven_no_effect(), "{refused:?}");
    assert!(matches!(
        &refused,
        OrderedJournalBundleFailure::Journal {
            journal,
            failure: OrderedJournalPublicationFailure::PositionConflict(found),
        } if *journal == transitions() && found.position() == 2
    ));
    assert_eq!(writes(serving), quiet, "the refused bundle wrote");
    assert_holds(serving, commits(), 1);
    assert_holds(serving, ledger(), 0);

    let corrected = bundle(
        serving,
        world.placement(),
        &[(commits(), 2), (transitions(), 3), (ledger(), 1)],
    )
    .publish_after_writer()
    .expect("the corrected bundle commits");
    assert!(matches!(
        corrected.entry(transitions()),
        Some(OrderedJournalPublished::Committed(found)) if found.position() == 3
    ));
    assert_holds(serving, commits(), 2);
    assert_holds(serving, ledger(), 1);
}

#[test]
fn staging_refuses_gaps_unregistered_journals_and_empty_payloads() {
    let world = PhysicalResidencyStoreWorld::initialize_for_recovery("journal-bundle-staging")
        .expect("journal store");
    let serving = world.serving();
    let placement = world.placement();
    let mut staged = serving.ordered_journal_bundle();
    staged
        .stage(commits(), entry(commits(), 1, placement))
        .unwrap();
    assert_eq!(
        staged.stage(commits(), entry(commits(), 3, placement)),
        Err(OrderedJournalBundleDenial::NonConsecutivePosition {
            staged: 1,
            requested: 3
        })
    );
    let unregistered = OrderedJournalName::new("court.unregistered").unwrap();
    assert_eq!(
        staged.stage(unregistered, entry(unregistered, 1, placement)),
        Err(OrderedJournalBundleDenial::Unregistered)
    );
    let empty = OrderedJournalPublication::new(
        1,
        Vec::new(),
        placement,
        PhysicalMutationDeadline::after_milliseconds(30_000).unwrap(),
    );
    assert_eq!(
        staged.stage(ledger(), empty),
        Err(OrderedJournalBundleDenial::EmptyPayload)
    );
    assert_eq!((staged.len(), staged.journals_staged()), (1, 1));
    assert!(matches!(
        serving.ordered_journal_bundle().publish_after_writer(),
        Err(OrderedJournalBundleFailure::Empty)
    ));
}

#[test]
fn reordered_bundle_retry_returns_staging_order_without_writing() {
    let world = PhysicalResidencyStoreWorld::initialize_for_recovery("journal-bundle-reorder")
        .expect("journal store");
    let serving = world.serving();
    let placement = world.placement();
    let first = bundle(
        serving,
        placement,
        &[
            (commits(), 1),
            (transitions(), 1),
            (commits(), 2),
            (ledger(), 1),
        ],
    )
    .publish_after_writer()
    .expect("initial bundle commits");
    let first_names: Vec<_> = first.entries().iter().map(|(n, _)| *n).collect();
    assert_eq!(
        first_names,
        vec![commits(), transitions(), commits(), ledger()]
    );

    let quiet = writes(serving);
    let retried = bundle(
        serving,
        placement,
        &[
            (ledger(), 1),
            (commits(), 1),
            (commits(), 2),
            (transitions(), 1),
        ],
    )
    .publish_after_writer()
    .expect("reordered retry resolves to already committed");
    assert_eq!(writes(serving), quiet, "reordered retry must not write");
    assert_eq!(retried.achieved_durability(), None);
    let retried_names: Vec<_> = retried.entries().iter().map(|(n, _)| *n).collect();
    assert_eq!(
        retried_names,
        vec![ledger(), commits(), commits(), transitions()]
    );
}
