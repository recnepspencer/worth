//! Staging fails closed: foreign runtimes, mismatched values, other
//! sessions' members, forged locators, the reserved ledger, bad chunks and
//! a busy door all refuse before any effect.
use sha2::{Digest, Sha256};
use worth_execution::{CancellationSource, ExecutionRequest, SerialMemoryBudget, SerialRequest};

use super::super::ledger_name;
use super::fixture::*;
use crate::physical_runtime::{
    AnchoredRecordMember, AnchoredRecordMemberLocator, AnchoredRecordName,
    AnchoredRecordPublication, AnchoredRecordPublicationFailure as Failure,
    AnchoredRecordPublicationStart, AnchoredRecordStagingRefusal as Refusal,
    ANCHORED_RECORD_MEMBER_LOCATOR_BYTES,
};

fn staging(failure: Result<impl Sized, Failure>) -> Option<Refusal> {
    match failure {
        Err(Failure::Staging(refusal)) => Some(refusal),
        _ => None,
    }
}

#[test]
fn a_session_refuses_foreign_runtimes_mismatched_values_and_other_sessions_members() {
    let (home, foreign) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let serving = initialize(home.path());
    let other = initialize(foreign.path());
    let (records, other_records) = (
        serving.anchored_records().unwrap(),
        other.anchored_records().unwrap(),
    );
    let mut first = records
        .begin_staging(target(), 0, placement(), deadline())
        .unwrap();
    assert_eq!(
        staging(records.begin_staging(target(), 0, placement(), deadline())),
        Some(Refusal::SessionOpen)
    );
    let member = first
        .stage(&records, isolated_chunk(1, 64 * KIB), None)
        .unwrap();
    assert_eq!(
        staging(first.stage(&other_records, isolated_chunk(2, KIB), None)),
        Some(Refusal::ForeignSession)
    );
    let quiet = serving.physical_mutation_observation();
    let staged = || {
        vec![AnchoredRecordMember::Staged {
            member: member.clone(),
        }]
    };
    let elsewhere = AnchoredRecordPublication::new(
        AnchoredRecordName::new("other.value").unwrap(),
        0,
        b"other".to_vec(),
        placement(),
        deadline(),
    )
    .with_members(staged());
    assert_eq!(
        staging(first.finalize(&records, elsewhere)),
        Some(Refusal::SessionMismatch)
    );
    assert_eq!(
        staging(first.finalize(&records, value(5, b"stale", staged()))),
        Some(Refusal::SessionMismatch)
    );
    assert_eq!(
        staging(records.publish(value(0, b"ordinary", staged()))),
        Some(Refusal::StagedMemberNotAdmitted { index: 0 })
    );
    let forged = vec![AnchoredRecordMember::Carried {
        locator: member.locator(),
    }];
    assert!(matches!(
        records.publish(value(0, b"forged", forged)),
        Err(Failure::CarriedMemberNotCurrent { index: 0 })
    ));
    assert_eq!(
        serving.physical_mutation_observation(),
        quiet,
        "refusals wrote"
    );
    first.abort(&records).unwrap();

    let mut second = records
        .begin_staging(target(), 0, placement(), deadline())
        .unwrap();
    let own = second
        .stage(&records, isolated_chunk(3, 64 * KIB), None)
        .unwrap();
    let mixed = vec![
        AnchoredRecordMember::Staged { member: own },
        AnchoredRecordMember::Staged { member },
    ];
    assert_eq!(
        staging(second.finalize(&records, value(0, b"mixed", mixed))),
        Some(Refusal::StagedMemberNotAdmitted { index: 1 })
    );
    assert!(records.read(target(), 1 << 20).unwrap().is_none());
}

#[test]
fn staging_refuses_the_ledger_name_bad_chunks_and_a_busy_door_before_any_effect() {
    let directory = tempfile::tempdir().unwrap();
    let serving = initialize(directory.path());
    let records = serving.anchored_records().unwrap();
    let quiet = serving.physical_mutation_observation();
    let ledger = AnchoredRecordPublication::new(
        ledger_name(),
        0,
        b"forged ledger".to_vec(),
        placement(),
        deadline(),
    );
    assert_eq!(
        staging(records.publish(ledger)),
        Some(Refusal::ReservedLedger)
    );
    assert_eq!(
        staging(records.begin_staging(ledger_name(), 0, placement(), deadline())),
        Some(Refusal::ReservedLedger)
    );
    assert!(matches!(
        records.begin_staging(target(), 3, placement(), deadline()),
        Err(Failure::GenerationConflict { current: 0 })
    ));
    let mut session = records
        .begin_staging(target(), 0, placement(), deadline())
        .unwrap();
    let honest = bytes(1, 4 * KIB);
    let mismatched = AnchoredRecordMember::NewIsolated {
        key: Sha256::digest(bytes(2, 4 * KIB)).into(),
        bytes: honest,
    };
    assert!(matches!(
        session.stage(&records, mismatched, None),
        Err(Failure::MemberKeyMismatch { index: 0 })
    ));
    assert!(matches!(
        session.stage(&records, isolated_chunk(3, 17 << 20), None),
        Err(Failure::MemberTooLarge { index: 0 })
    ));
    let carried = AnchoredRecordMember::Carried {
        locator: AnchoredRecordMemberLocator::from_bytes(
            &[1; ANCHORED_RECORD_MEMBER_LOCATOR_BYTES],
        )
        .unwrap(),
    };
    assert_eq!(
        staging(session.stage(&records, carried, None)),
        Some(Refusal::NotNewContent)
    );
    assert_eq!(
        serving.physical_mutation_observation(),
        quiet,
        "refusals wrote"
    );

    let host = SerialRequest::from_memory(
        SerialMemoryBudget::new(None),
        CancellationSource::new().token(),
        None,
    );
    let (view, _) = ExecutionRequest::serial(&host)
        .run_native_with_checkpoint(|context| context.retain_interruption_view(None))
        .unwrap();
    let other = AnchoredRecordPublication::new(
        AnchoredRecordName::new("other.value").unwrap(),
        0,
        b"in flight".to_vec(),
        placement(),
        deadline(),
    );
    let AnchoredRecordPublicationStart::Ready {
        operation,
        recovery,
    } = records.start_publication(other, view.unwrap())
    else {
        panic!("an ordinary publication is admitted");
    };
    assert!(matches!(
        session.stage(&records, isolated_chunk(4, KIB), None),
        Err(Failure::PublicationBusy)
    ));
    drop((operation, recovery));
    session
        .stage(&records, isolated_chunk(4, KIB), None)
        .unwrap();
}
