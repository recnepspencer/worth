use super::*;
use sha2::{Digest, Sha256};
use worth_foundational::facade::{
    DurableCompositeCommitIdentity, DurableWorldOwnerIdentity, HomeIdentity, WorldOwnerSlotIdentity,
};

fn accepted_row(
    owner: DurableWorldOwnerIdentity,
    ordinal: u64,
    payload: &[u8],
) -> QueryAcceptedOutputReference {
    QueryAcceptedOutputRecord {
        commit: DurableCompositeCommitIdentity::from_recorded(owner, ordinal),
        branch: "main".to_owned(),
        producer: "producer.a".to_owned(),
        scope: (1, 2, 3),
        partition: [7; 32],
        payload: QueryOutputBlob {
            sha256: Sha256::digest(payload).into(),
            bytes: payload.len() as u64,
        },
    }
}

#[test]
fn delayed_older_accepted_output_cannot_overwrite_newer_same_slot_commit() {
    let home = HomeIdentity::from_observed_bytes([0x11; 16]).unwrap();
    let owner =
        DurableWorldOwnerIdentity::from_recorded(home, WorldOwnerSlotIdentity::from_recorded(1));
    let mut ledger = QueryObligationLedger::empty(home);
    let mut generations = QueryObligationPublicationGenerations::from_journal(&ledger);

    let newer = accepted_row(owner, 5, b"commit-5");
    let frame5 = ledger.prepare(newer.clone(), &mut generations).unwrap();
    ledger.readmit(frame5).unwrap();

    // Delayed older commit for the same slot must not regress the ledger.
    let older = accepted_row(owner, 3, b"commit-3");
    let frame3 = ledger.prepare(older, &mut generations).unwrap();
    ledger.readmit(frame3).unwrap();

    let key = (
        "main".to_owned(),
        "producer.a".to_owned(),
        (1, 2, 3),
        [7; 32],
    );
    let retained = ledger
        .output
        .accepted
        .get(&key)
        .expect("slot remains present");
    assert_eq!(retained.commit.ordinal(), 5);
    assert_eq!(
        retained.payload,
        accepted_row(owner, 5, b"commit-5").payload
    );

    // A strictly newer commit for the same slot advances the ledger.
    let newest = accepted_row(owner, 7, b"commit-7");
    let frame7 = ledger.prepare(newest, &mut generations).unwrap();
    ledger.readmit(frame7).unwrap();

    let retained = ledger
        .output
        .accepted
        .get(&key)
        .expect("slot remains present");
    assert_eq!(retained.commit.ordinal(), 7);
    assert_eq!(
        retained.payload,
        accepted_row(owner, 7, b"commit-7").payload
    );
}

#[test]
fn a_settlement_group_is_prepared_and_accepted_as_complete_journal_frames() {
    let home = HomeIdentity::from_observed_bytes([0x11; 16]).unwrap();
    let owner =
        DurableWorldOwnerIdentity::from_recorded(home, WorldOwnerSlotIdentity::from_recorded(1));
    let mut ledger = QueryObligationLedger::empty(home);
    let mut generations = QueryObligationPublicationGenerations::from_journal(&ledger);
    let first = accepted_row(owner, 7, b"first");
    let mut second = accepted_row(owner, 7, b"second");
    second.scope.1 += 1;
    let rows = vec![first.clone(), second.clone()];
    let staged = ledger
        .prepare(
            QueryObligationRecord::PreparedSettlementOutputs(rows.clone()),
            &mut generations,
        )
        .unwrap();
    ledger
        .readmit(QueryObligationFrame::readmit(staged.bytes()).unwrap())
        .unwrap();
    assert_eq!(
        ledger.output.prepared_settlements.get(&first.commit),
        Some(&rows)
    );
    assert!(ledger.output.accepted.is_empty());

    assert!(ledger.prepare(first.clone(), &mut generations).is_err());
    let partial = QueryObligationRecord::AcceptedOutputGroup(vec![first.clone()]);
    assert!(ledger.prepare(partial, &mut generations).is_err());

    let mixed = QueryObligationRecord::AcceptedOutputGroup(vec![
        first,
        accepted_row(owner, 8, b"foreign commit"),
    ]);
    assert!(ledger.prepare(mixed, &mut generations).is_err());
    assert!(ledger.output.accepted.is_empty());

    let accepted = ledger
        .prepare(
            QueryObligationRecord::AcceptedOutputGroup(rows),
            &mut generations,
        )
        .unwrap();
    ledger
        .readmit(QueryObligationFrame::readmit(accepted.bytes()).unwrap())
        .unwrap();
    assert_eq!(ledger.output.accepted.len(), 2);
    assert!(ledger.output.prepared_settlements.is_empty());
}

#[test]
fn a_replayed_discharge_removes_only_its_prepared_settlement() {
    let home = HomeIdentity::from_observed_bytes([0x11; 16]).unwrap();
    let owner =
        DurableWorldOwnerIdentity::from_recorded(home, WorldOwnerSlotIdentity::from_recorded(1));
    let mut ledger = QueryObligationLedger::empty(home);
    let mut generations = QueryObligationPublicationGenerations::from_journal(&ledger);
    let released = accepted_row(owner, 1, b"released");
    let unresolved = accepted_row(owner, 2, b"unresolved");
    for row in [&released, &unresolved] {
        let frame = ledger
            .prepare(
                QueryObligationRecord::PreparedSettlementOutputs(vec![row.clone()]),
                &mut generations,
            )
            .unwrap();
        ledger.readmit(frame).unwrap();
    }
    let discharge = QueryObligationRecord::DischargedSettlementOutputs(released.commit);
    let frame = ledger.prepare(discharge.clone(), &mut generations).unwrap();
    ledger
        .readmit(QueryObligationFrame::readmit(frame.bytes()).unwrap())
        .unwrap();
    assert!(ledger.prepare(discharge, &mut generations).is_err());
    assert_eq!(ledger.output.prepared_settlements.len(), 1);
    assert_eq!(
        ledger.output.prepared_settlements[&unresolved.commit],
        [unresolved]
    );
    assert!(ledger.output.accepted.is_empty());
}

#[test]
fn accepted_output_frames_hold_fixed_width_blob_identity() {
    let home = HomeIdentity::from_observed_bytes([0x11; 16]).unwrap();
    let owner =
        DurableWorldOwnerIdentity::from_recorded(home, WorldOwnerSlotIdentity::from_recorded(1));
    let mut ledger = QueryObligationLedger::empty(home);
    let mut generations = QueryObligationPublicationGenerations::from_journal(&ledger);
    let mut row = accepted_row(owner, 1, b"output");
    row.payload.bytes = 9 * 1024 * 1024;
    let frame = ledger.prepare(row.clone(), &mut generations).unwrap();
    assert!(frame.bytes().len() <= 4096);
    ledger
        .readmit(QueryObligationFrame::readmit(frame.bytes()).unwrap())
        .unwrap();
    assert_eq!(ledger.output.accepted.values().next(), Some(&row));
}

#[test]
fn oversized_control_frames_have_a_typed_size_denial() {
    let home = HomeIdentity::from_observed_bytes([0x11; 16]).unwrap();
    let owner =
        DurableWorldOwnerIdentity::from_recorded(home, WorldOwnerSlotIdentity::from_recorded(1));
    let ledger = QueryObligationLedger::empty(home);
    let mut generations = QueryObligationPublicationGenerations::from_journal(&ledger);
    let mut row = accepted_row(owner, 1, b"x");
    let small = ledger.prepare(row.clone(), &mut generations).unwrap();
    let limit = QUERY_OBLIGATION_FRAME_MAX_BYTES;
    row.producer
        .push_str(&"x".repeat(limit as usize - small.bytes().len()));
    let at_limit = ledger.prepare(row.clone(), &mut generations).unwrap();
    assert_eq!(at_limit.bytes().len() as u64, limit);
    assert!(QueryObligationFrame::readmit(at_limit.bytes()).is_ok());

    row.producer.push('x');
    let oversized_wire = crate::query_obligations::codec::encode(
        home,
        at_limit.position(),
        [0; 32],
        at_limit.publication_generation(),
        row.clone().into(),
        None,
    );
    let expected = QueryObligationDenial::FrameTooLarge {
        bytes: limit as usize + 1,
        maximum: limit,
    };
    assert_eq!(
        QueryObligationFrame::readmit(oversized_wire.bytes()),
        Err(expected.clone())
    );
    assert_eq!(ledger.prepare(row, &mut generations), Err(expected));
    assert_eq!(ledger.position(), 0);
}

#[test]
fn old_inline_output_is_read_as_a_reference_without_rewriting_its_prefix() {
    let home = HomeIdentity::from_observed_bytes([0x11; 16]).unwrap();
    let owner =
        DurableWorldOwnerIdentity::from_recorded(home, WorldOwnerSlotIdentity::from_recorded(1));
    let mut ledger = QueryObligationLedger::empty(home);
    let mut generations = QueryObligationPublicationGenerations::from_journal(&ledger);
    let payload = vec![0x67; 80 * 1024];
    let row = accepted_row(owner, 1, &payload);
    let current = ledger.prepare(row.clone(), &mut generations).unwrap();
    let mut old = current.bytes()[..current.bytes().len() - 40 - 32].to_vec();
    old[8..12].copy_from_slice(&2u32.to_le_bytes());
    old.extend_from_slice(&(payload.len() as u64).to_le_bytes());
    old.extend_from_slice(&payload);
    let checksum = Sha256::digest(&old);
    old.extend_from_slice(&checksum);
    let (decoded, inline) = QueryObligationFrame::readmit_with_legacy_outputs(&old).unwrap();
    assert_eq!(decoded.bytes(), old);
    assert_eq!(inline, [(row.payload, payload.as_slice())]);
    ledger.readmit(decoded).unwrap();
    assert!(ledger
        .output_blob_references()
        .retained()
        .contains(&row.payload));
    let next = ledger
        .prepare(accepted_row(owner, 2, b"new"), &mut generations)
        .unwrap();
    assert_eq!(&next.bytes()[8..12], &4u32.to_le_bytes());
    ledger.readmit(next).unwrap();
}
