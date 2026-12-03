use super::*;
use worth_foundational::facade::{
    DurableCompositeCommitIdentity, DurableWorldOwnerIdentity, HomeIdentity, WorldOwnerSlotIdentity,
};

fn accepted_row(
    owner: DurableWorldOwnerIdentity,
    ordinal: u64,
    payload: &[u8],
) -> QueryAcceptedOutputRecord {
    QueryAcceptedOutputRecord {
        commit: DurableCompositeCommitIdentity::from_recorded(owner, ordinal),
        branch: "main".to_owned(),
        producer: "producer.a".to_owned(),
        scope: (1, 2, 3),
        partition: [7; 32],
        payload: payload.to_vec(),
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
    assert_eq!(retained.payload, b"commit-5");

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
    assert_eq!(retained.payload, b"commit-7");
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
fn large_accepted_groups_round_trip_and_oversized_frames_refuse() {
    let home = HomeIdentity::from_observed_bytes([0x11; 16]).unwrap();
    let owner =
        DurableWorldOwnerIdentity::from_recorded(home, WorldOwnerSlotIdentity::from_recorded(1));
    let mut ledger = QueryObligationLedger::empty(home);
    let mut generations = QueryObligationPublicationGenerations::from_journal(&ledger);
    let payload = vec![0xa5; 1024 * 1024];
    let row = accepted_row(owner, 1, &payload);
    let frame = ledger
        .prepare(
            QueryObligationRecord::AcceptedOutputGroup(vec![row.clone()]),
            &mut generations,
        )
        .unwrap();
    ledger
        .readmit(QueryObligationFrame::readmit(frame.bytes()).unwrap())
        .unwrap();
    assert_eq!(ledger.output.accepted.values().next(), Some(&row));

    let frame_overhead = frame.bytes().len() - payload.len();
    let largest_payload = QUERY_OBLIGATION_FRAME_MAX_BYTES as usize - frame_overhead;
    let at_limit = ledger
        .prepare(
            QueryObligationRecord::AcceptedOutputGroup(vec![accepted_row(
                owner,
                2,
                &vec![0; largest_payload],
            )]),
            &mut generations,
        )
        .unwrap();
    assert_eq!(
        at_limit.bytes().len() as u64,
        QUERY_OBLIGATION_FRAME_MAX_BYTES
    );
    assert!(QueryObligationFrame::readmit(at_limit.bytes()).is_ok());
    let oversized = QueryObligationRecord::AcceptedOutputGroup(vec![accepted_row(
        owner,
        2,
        &vec![0; largest_payload + 1],
    )]);
    let oversized_wire = crate::query_obligations::codec::encode(
        home,
        at_limit.position(),
        frame.digest(),
        at_limit.publication_generation(),
        oversized.clone(),
        None,
    );
    assert_eq!(
        oversized_wire.bytes().len() as u64,
        QUERY_OBLIGATION_FRAME_MAX_BYTES + 1
    );
    assert!(matches!(
        QueryObligationFrame::readmit(oversized_wire.bytes()),
        Err(QueryObligationDenial::MalformedFrame)
    ));
    assert!(matches!(
        ledger.prepare(oversized, &mut generations),
        Err(QueryObligationDenial::MalformedFrame)
    ));
    assert_eq!(ledger.position(), 1);
}
