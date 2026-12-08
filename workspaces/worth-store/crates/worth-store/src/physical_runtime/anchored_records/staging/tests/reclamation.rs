//! Aborted, dropped and reopened sessions leave the target's value untouched
//! and release every record their ledger lists, never a live member.
use super::fixture::*;
use crate::physical_runtime::{
    AnchoredRecordMember, AnchoredRecordPublicationFailure as Failure,
    AnchoredRecordStagingReclamation as Reclamation, AnchoredRecordStagingRefusal as Refusal,
    ServingPhysicalRuntime,
};

const CHUNK: usize = 200 * KIB;

/// Publishes generation 1 with one isolated member; returns its value.
fn publish_live_value(serving: &ServingPhysicalRuntime) -> crate::physical_runtime::AnchoredRecord {
    let records = serving.anchored_records().unwrap();
    records
        .publish(value(0, b"live value", vec![isolated_chunk(50, CHUNK)]))
        .unwrap();
    records.read(target(), 1 << 20).unwrap().unwrap()
}

fn assert_live_value_untouched(
    serving: &ServingPhysicalRuntime,
    live: &crate::physical_runtime::AnchoredRecord,
) {
    let records = serving.anchored_records().unwrap();
    assert_eq!(
        records.read(target(), 1 << 20).unwrap().as_ref(),
        Some(live)
    );
    let member = live.members()[0];
    assert_eq!(
        records.read_member(target(), member, 1 << 20).unwrap(),
        bytes(50, CHUNK),
        "no live member is ever released"
    );
}

#[test]
fn abort_releases_every_staged_record_and_leaves_the_value_untouched() {
    let directory = tempfile::tempdir().unwrap();
    let serving = initialize(directory.path());
    let live = publish_live_value(&serving);
    let records = serving.anchored_records().unwrap();
    let mut session = records
        .begin_staging(target(), 1, placement(), deadline())
        .unwrap();
    for seed in 1..=3 {
        session
            .stage(&records, isolated_chunk(seed, CHUNK), None)
            .unwrap();
    }
    let ledgered = ledger_records(&serving);
    assert_eq!(ledgered.len(), 6, "three chunks and three frames");
    assert!(ledgered
        .iter()
        .all(|locator| routed(&serving, locator.record())));
    assert_eq!(
        session.abort(&records).unwrap(),
        Reclamation::Released { records: 6 }
    );
    for locator in ledgered {
        assert!(
            !routed(&serving, locator.record()),
            "aborted records are released"
        );
    }
    assert!(!ledger_holds_members(&serving));
    assert_live_value_untouched(&serving, &live);
}

#[test]
fn a_dropped_session_is_reclaimed_before_the_next_session_stages() {
    let directory = tempfile::tempdir().unwrap();
    let serving = initialize(directory.path());
    let live = publish_live_value(&serving);
    let records = serving.anchored_records().unwrap();
    let mut dropped = records
        .begin_staging(target(), 1, placement(), deadline())
        .unwrap();
    for seed in 1..=2 {
        dropped
            .stage(&records, isolated_chunk(seed, CHUNK), None)
            .unwrap();
    }
    drop(dropped);
    let abandoned = ledger_records(&serving);
    assert!(
        abandoned
            .iter()
            .all(|locator| routed(&serving, locator.record())),
        "a dropped session's records stay ledgered, not lost"
    );

    let mut session = records
        .begin_staging(target(), 1, placement(), deadline())
        .unwrap();
    assert!(
        abandoned
            .iter()
            .all(|locator| !routed(&serving, locator.record())),
        "opening the next session releases the abandoned ledger"
    );
    assert!(matches!(
        records.reclaim_abandoned_staging(placement(), deadline()),
        Err(Failure::Staging(Refusal::SessionOpen))
    ));
    session
        .stage(&records, isolated_chunk(3, CHUNK), None)
        .unwrap();
    drop(session);
    let abandoned = ledger_records(&serving);
    assert_eq!(
        records
            .reclaim_abandoned_staging(placement(), deadline())
            .unwrap(),
        Reclamation::Released { records: 3 },
        "the chunk, the carried empty frame and the selected frame"
    );
    assert!(abandoned
        .iter()
        .all(|locator| !routed(&serving, locator.record())));
    assert_eq!(
        records
            .reclaim_abandoned_staging(placement(), deadline())
            .unwrap(),
        Reclamation::Nothing
    );
    assert_live_value_untouched(&serving, &live);
}

#[test]
fn reopening_after_uncommitted_staging_keeps_the_value_and_reclaims_the_ledger() {
    let directory = tempfile::tempdir().unwrap();
    let serving = initialize(directory.path());
    let live = publish_live_value(&serving);
    let records = serving.anchored_records().unwrap();
    let mut stale_session = records
        .begin_staging(target(), 1, placement(), deadline())
        .unwrap();
    let mut first_batch = stale_session
        .stage_batch(
            &records,
            vec![inline_member(1, KIB), inline_member(2, KIB)],
            None,
        )
        .unwrap();
    let stale_member = first_batch.remove(0);
    stale_session
        .stage_batch(
            &records,
            vec![inline_member(3, KIB), inline_member(4, KIB)],
            None,
        )
        .unwrap();
    let ledgered = ledger_records(&serving);
    assert_eq!(ledgered.len(), 6, "two ledger frames and four members");
    let _closed = serving.close();

    let serving = reopen(directory.path());
    assert_live_value_untouched(&serving, &live);
    assert!(
        ledgered
            .iter()
            .all(|locator| routed(&serving, locator.record())),
        "the durable ledger names every staged record across reopen"
    );
    let records = serving.anchored_records().unwrap();
    assert!(matches!(
        stale_session.stage(&records, isolated_chunk(3, CHUNK), None),
        Err(Failure::Staging(Refusal::ForeignSession))
    ));
    let mut session = records
        .begin_staging(target(), 1, placement(), deadline())
        .unwrap();
    assert!(
        ledgered
            .iter()
            .all(|locator| !routed(&serving, locator.record())),
        "the first session after reopen reclaims the prior incarnation's ledger"
    );
    let stale = vec![AnchoredRecordMember::Staged {
        member: stale_member,
    }];
    assert!(matches!(
        session.finalize(&records, value(1, b"stale", stale)),
        Err(Failure::Staging(Refusal::StagedMemberNotAdmitted {
            index: 0
        }))
    ));
    let fresh = session
        .stage(&records, isolated_chunk(4, CHUNK), None)
        .unwrap();
    let published = session
        .finalize(
            &records,
            value(
                1,
                b"after reopen",
                vec![AnchoredRecordMember::Staged { member: fresh }],
            ),
        )
        .unwrap();
    assert_eq!(published.version().generation(), 2);
    assert_eq!(
        records
            .read_member(target(), published.members()[0], 1 << 20)
            .unwrap(),
        bytes(4, CHUNK)
    );
    assert!(!routed(&serving, live.members()[0].record()));
    drop(stale_session);
}

#[test]
fn finalize_hitting_already_published_empties_its_unused_staged_ledger() {
    use crate::physical_runtime::AnchoredRecordPublished;

    let directory = tempfile::tempdir().unwrap();
    let serving = initialize(directory.path());
    let records = serving.anchored_records().unwrap();
    let mut session = records
        .begin_staging(target(), 0, placement(), deadline())
        .unwrap();
    let c1 = session
        .stage(&records, isolated_chunk(31, CHUNK), None)
        .unwrap();
    let c2 = session
        .stage(&records, isolated_chunk(32, CHUNK), None)
        .unwrap();
    let staged_ledger = ledger_records(&serving);
    assert_eq!(staged_ledger.len(), 4);

    // Another writer publishes the exact same content before session.finalize.
    let published = records
        .publish(value(
            0,
            b"identical",
            vec![isolated_chunk(31, CHUNK), isolated_chunk(32, CHUNK)],
        ))
        .unwrap();
    let live_members = published.members().to_vec();

    let receipt = session
        .finalize(
            &records,
            value(
                0,
                b"identical",
                vec![
                    AnchoredRecordMember::Staged { member: c1 },
                    AnchoredRecordMember::Staged { member: c2 },
                ],
            ),
        )
        .unwrap();
    assert!(matches!(
        receipt,
        AnchoredRecordPublished::AlreadyPublished(_)
    ));
    assert!(!ledger_holds_members(&serving));
    for locator in staged_ledger {
        assert!(
            !routed(&serving, locator.record()),
            "unused staged records must be emptied on AlreadyPublished finalize"
        );
    }
    assert_eq!(
        records
            .reclaim_abandoned_staging(placement(), deadline())
            .unwrap(),
        Reclamation::Nothing
    );
    assert_eq!(
        records
            .read_member(target(), live_members[0], 1 << 20)
            .unwrap(),
        bytes(31, CHUNK)
    );
    assert_eq!(
        records
            .read_member(target(), live_members[1], 1 << 20)
            .unwrap(),
        bytes(32, CHUNK)
    );
}
