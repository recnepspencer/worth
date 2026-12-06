//! A final value adopts its session's staged chunks without rewriting them,
//! and the same root step empties the ledger; a later generation carries
//! unchanged chunks and stages only the dirty ones.
use super::fixture::*;
use crate::physical_runtime::{
    AnchoredRecordMember, AnchoredRecordMemberLocator, AnchoredRecordStagedMember,
    ServingPhysicalRuntime,
};

const CHUNK: usize = 300 * KIB;

/// Publishes generation 1 from four staged isolated chunks and one inline
/// member written at finalization. Returns the staged handles.
fn publish_first_generation(serving: &ServingPhysicalRuntime) -> Vec<AnchoredRecordStagedMember> {
    let records = serving.anchored_records().unwrap();
    let mut session = records
        .begin_staging(target(), 0, placement(), deadline())
        .unwrap();
    let staged = (1..=4)
        .map(|seed| {
            session
                .stage(&records, isolated_chunk(seed, CHUNK), None)
                .unwrap()
        })
        .collect::<Vec<_>>();
    assert_eq!(session.staged_chunks(), 4);
    assert!(
        records.read(target(), 1 << 20).unwrap().is_none(),
        "staging leaves the target untouched until its anchor advances"
    );
    let ledgered = ledger_records(serving);
    // Four chunks, three superseded frames and the selected frame.
    assert_eq!(ledgered.len(), 8);
    let mut members = vec![inline_member(9, 97)];
    members.extend(
        staged
            .iter()
            .cloned()
            .map(|member| AnchoredRecordMember::Staged { member }),
    );
    let published = session
        .finalize(&records, value(0, b"generation one", members))
        .unwrap();
    assert_eq!(published.version().generation(), 1);
    assert_eq!(
        &published.members()[1..],
        staged
            .iter()
            .map(AnchoredRecordStagedMember::locator)
            .collect::<Vec<_>>(),
        "adopted chunks keep the records staging wrote, in the value's order"
    );
    assert_eq!(
        ledger_members(serving),
        0,
        "finalization empties the ledger"
    );
    let next = records.begin_staging(target(), 1, placement(), deadline());
    assert!(next.is_ok(), "a finalized session frees the staging slot");
    drop((next, session));
    for locator in ledgered {
        let adopted = staged.iter().any(|member| member.locator() == locator);
        assert_eq!(
            routed(serving, locator.record()),
            adopted,
            "only adopted ledger records stay routed"
        );
    }
    staged
}

fn assert_reads(
    serving: &ServingPhysicalRuntime,
    locator: AnchoredRecordMemberLocator,
    seed: u8,
    length: usize,
) {
    let records = serving.anchored_records().unwrap();
    let read = records.read_member(target(), locator, 1 << 30).unwrap();
    assert_eq!(read, bytes(seed, length));
}

#[test]
fn a_final_value_adopts_staged_chunks_and_empties_the_ledger_in_one_root_step() {
    let directory = tempfile::tempdir().unwrap();
    let serving = initialize(directory.path());
    let staged = publish_first_generation(&serving);
    for (seed, member) in (1..=4).zip(&staged) {
        assert_reads(&serving, member.locator(), seed, CHUNK);
    }
    let records = serving.anchored_records().unwrap();
    let value = records.read(target(), 1 << 20).unwrap().unwrap();
    assert_eq!(value.bytes(), b"generation one");
    assert_eq!(value.members().len(), 5);
    assert_eq!(
        records
            .read_member(target(), value.members()[0], 1 << 20)
            .unwrap(),
        bytes(9, 97)
    );
}

#[test]
fn a_second_generation_carries_unchanged_chunks_and_stages_only_dirty_ones() {
    let directory = tempfile::tempdir().unwrap();
    let serving = initialize(directory.path());
    let first = publish_first_generation(&serving);
    let records = serving.anchored_records().unwrap();
    let previous = records.read(target(), 1 << 20).unwrap().unwrap();
    let (replaced_inline, replaced_record) = (previous.members()[0], previous.version().record());

    let mut session = records
        .begin_staging(target(), 1, placement(), deadline())
        .unwrap();
    let dirty = session
        .stage(&records, isolated_chunk(20, CHUNK), None)
        .unwrap();
    let carried = |index: usize| AnchoredRecordMember::Carried {
        locator: first[index].locator(),
    };
    let members = vec![
        carried(0),
        AnchoredRecordMember::Staged {
            member: dirty.clone(),
        },
        carried(2),
        carried(3),
    ];
    let published = session
        .finalize(&records, value(1, b"generation two", members))
        .unwrap();
    assert_eq!(published.version().generation(), 2);
    assert_eq!(
        published.members(),
        [
            first[0].locator(),
            dirty.locator(),
            first[2].locator(),
            first[3].locator()
        ],
        "carried chunks keep their generation-one records: none is rewritten"
    );
    for (seed, locator) in [(1, first[0].locator()), (20, dirty.locator())] {
        assert_reads(&serving, locator, seed, CHUNK);
    }
    for (seed, index) in [(3, 2), (4, 3)] {
        assert_reads(&serving, first[index].locator(), seed, CHUNK);
    }
    for released in [
        first[1].locator().record(),
        replaced_inline.record(),
        replaced_record,
    ] {
        assert!(
            !routed(&serving, released),
            "the replaced value and members are released"
        );
    }
    assert_eq!(ledger_members(&serving), 0);
}

#[test]
fn partial_adoption_releases_unused_staged_chunks_atomically() {
    let directory = tempfile::tempdir().unwrap();
    let serving = initialize(directory.path());
    let records = serving.anchored_records().unwrap();
    let mut session = records
        .begin_staging(target(), 0, placement(), deadline())
        .unwrap();
    let c1 = session
        .stage(&records, isolated_chunk(1, CHUNK), None)
        .unwrap();
    let c2 = session
        .stage(&records, isolated_chunk(2, CHUNK), None)
        .unwrap();
    let c3 = session
        .stage(&records, isolated_chunk(3, CHUNK), None)
        .unwrap();
    let ledgered = ledger_records(&serving);
    let published = session
        .finalize(
            &records,
            value(
                0,
                b"partial",
                vec![
                    AnchoredRecordMember::Staged { member: c1.clone() },
                    AnchoredRecordMember::Staged { member: c3.clone() },
                ],
            ),
        )
        .unwrap();
    assert_eq!(published.members(), [c1.locator(), c3.locator()]);
    assert_reads(&serving, c1.locator(), 1, CHUNK);
    assert_reads(&serving, c3.locator(), 3, CHUNK);
    assert!(!routed(&serving, c2.locator().record()));
    for locator in ledgered {
        let adopted = locator == c1.locator() || locator == c3.locator();
        assert_eq!(routed(&serving, locator.record()), adopted);
    }
    assert_eq!(ledger_members(&serving), 0);
}

#[test]
fn start_finalize_holds_staging_slot_until_operation_completes() {
    use crate::physical_runtime::{
        AnchoredRecordPublicationFailure as Failure, AnchoredRecordPublicationStart,
        AnchoredRecordStagingReclamation as Reclamation, AnchoredRecordStagingRefusal as Refusal,
    };
    use worth_execution::{
        CancellationSource, ExecutionRequest, SerialMemoryBudget, SerialRequest,
    };

    let directory = tempfile::tempdir().unwrap();
    let serving = initialize(directory.path());
    let records = serving.anchored_records().unwrap();
    let mut session = records
        .begin_staging(target(), 0, placement(), deadline())
        .unwrap();
    let c1 = session
        .stage(&records, isolated_chunk(10, CHUNK), None)
        .unwrap();
    let c2 = session
        .stage(&records, isolated_chunk(11, CHUNK), None)
        .unwrap();

    let host = SerialRequest::from_memory(
        SerialMemoryBudget::new(None),
        CancellationSource::new().token(),
        None,
    );
    let (view, _) = ExecutionRequest::serial(&host)
        .run_native_with_checkpoint(|context| context.retain_interruption_view(None))
        .unwrap();
    let AnchoredRecordPublicationStart::Ready {
        operation,
        recovery: _recovery,
    } = session.start_finalize(
        &records,
        value(
            0,
            b"step-driven",
            vec![
                AnchoredRecordMember::Staged { member: c1.clone() },
                AnchoredRecordMember::Staged { member: c2.clone() },
            ],
        ),
        view.unwrap(),
    )
    else {
        panic!("start_finalize must admit");
    };

    // While finalizing operation is live, the staging slot remains held.
    assert!(matches!(
        records.reclaim_abandoned_staging(placement(), deadline()),
        Err(Failure::Staging(Refusal::SessionOpen))
    ));
    assert!(matches!(
        records.begin_staging(target(), 0, placement(), deadline()),
        Err(Failure::Staging(Refusal::SessionOpen))
    ));

    let receipt = records.drive_to_completion(operation).unwrap();
    assert_eq!(receipt.version().generation(), 1);
    assert_eq!(receipt.members(), [c1.locator(), c2.locator()]);
    assert_eq!(ledger_members(&serving), 0);
    assert_eq!(
        records
            .reclaim_abandoned_staging(placement(), deadline())
            .unwrap(),
        Reclamation::Nothing
    );
    assert_reads(&serving, c1.locator(), 10, CHUNK);
    assert_reads(&serving, c2.locator(), 11, CHUNK);
}
