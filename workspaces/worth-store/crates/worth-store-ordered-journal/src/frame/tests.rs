use super::*;

fn journal() -> OrderedJournalName {
    OrderedJournalName::relational_canonical_commits()
}

fn record(position: u64) -> PersistedRecordIdentity {
    PersistedRecordIdentity::new([3; 16], position).unwrap()
}

/// Builds headers for positions 1..=count, each from its predecessor alone.
fn chain(count: u64) -> Vec<JournalRecordHeader> {
    let mut headers: Vec<JournalRecordHeader> = Vec::new();
    for position in 1..=count {
        let head = headers
            .last()
            .map(|head| (head, SpineRecord::Persisted(record(head.position))));
        let next =
            JournalRecordHeader::successor(journal(), head, &position.to_le_bytes()).unwrap();
        assert_eq!(next.position, position);
        headers.push(next);
    }
    headers
}

/// Finds `target` from the record at `from`, counting visited headers.
fn lookup(headers: &[JournalRecordHeader], from: u64, target: u64) -> (u64, usize) {
    let mut current = &headers[from as usize - 1];
    let mut hops = 0;
    while current.position != target {
        let next = current
            .descend_toward(target)
            .expect("an earlier target is reachable");
        assert_eq!(next.persisted(), Some(record(next.position)));
        current = &headers[next.position as usize - 1];
        hops += 1;
    }
    (current.position, hops)
}

#[test]
fn spines_name_the_largest_aligned_predecessors() {
    let headers = chain(12);
    let positions = |p: usize| {
        headers[p - 1]
            .spine
            .iter()
            .map(|e| e.position)
            .collect::<Vec<_>>()
    };
    assert!(headers[0].spine.is_empty());
    assert_eq!(positions(2), [1]);
    assert_eq!(positions(9), [8]);
    assert_eq!(positions(12), [11, 10, 8]);
}

#[test]
fn every_target_is_reachable_in_logarithmic_hops() {
    let headers = chain(300);
    for target in 1..=300 {
        let (found, hops) = lookup(&headers, 300, target);
        assert_eq!(found, target);
        assert!(hops <= 2 * 9, "target {target} took {hops} hops");
    }
}

#[test]
fn records_round_trip_and_bind_their_payload() {
    let headers = chain(6);
    let header = &headers[5];
    let payload = 6_u64.to_le_bytes();
    let bytes = header.encode_record(&payload);
    assert_eq!(bytes.len(), header.encoded_bytes() + payload.len());
    let decoded =
        JournalRecordHeader::decode(&bytes, journal(), record(6), Some(bytes.len() as u64))
            .unwrap();
    assert_eq!(&decoded, header);
    decoded
        .verify_payload(&bytes[header.encoded_bytes()..])
        .unwrap();
    assert_eq!(
        decoded.verify_payload(b"other!!!"),
        Err(JournalFrameDenial::PayloadDigestMismatch)
    );
}

#[test]
fn decoding_refuses_foreign_or_damaged_headers() {
    let header = &chain(6)[5];
    let bytes = header.encode_record(&6_u64.to_le_bytes());
    let own = record(6);
    let length = Some(bytes.len() as u64);
    let mut magic = bytes.clone();
    magic[0] = b'X';
    assert_eq!(
        JournalRecordHeader::decode(&magic, journal(), own, length),
        Err(JournalFrameDenial::WrongMagic)
    );
    assert_eq!(
        JournalRecordHeader::decode(&bytes, journal(), own, Some(bytes.len() as u64 + 1)),
        Err(JournalFrameDenial::Malformed)
    );
    let mut wrong_spine = bytes.clone();
    wrong_spine[96] ^= 1;
    assert_eq!(
        JournalRecordHeader::decode(&wrong_spine, journal(), own, length),
        Err(JournalFrameDenial::Malformed)
    );
    assert_eq!(
        JournalRecordHeader::decode(&bytes[..40], journal(), own, length),
        Err(JournalFrameDenial::Truncated)
    );
}

/// Positions 3..=5 framed in one batch after a durable head at 2: each later
/// entry names its in-batch predecessors by batch ordinal, and decoding under
/// its own identity (same batch epoch) yields the same headers as framing
/// every entry after a durable predecessor. A record of another batch, or an
/// ordinal at or above the record's own, cannot satisfy an in-batch entry.
#[test]
fn in_batch_predecessors_resolve_against_the_decoded_record_identity() {
    let durable = chain(2);
    let batch = |ordinal| PersistedRecordIdentity::new([9; 16], ordinal).unwrap();
    let mut framed: Vec<(JournalRecordHeader, Vec<u8>)> = Vec::new();
    for (ordinal, position) in (1..=3_u64).zip(3..=5_u64) {
        let payload = position.to_le_bytes();
        let head = match framed.last() {
            Some((previous, _)) => (previous, SpineRecord::InBatch(ordinal - 1)),
            None => (&durable[1], SpineRecord::Persisted(record(2))),
        };
        let header = JournalRecordHeader::successor(journal(), Some(head), &payload).unwrap();
        let bytes = header.encode_record(&payload);
        framed.push((header, bytes));
    }
    let mut resolved: Vec<JournalRecordHeader> = Vec::new();
    for (ordinal, (_, bytes)) in (1..=3_u64).zip(&framed) {
        let length = Some(bytes.len() as u64);
        let decoded = JournalRecordHeader::decode(bytes, journal(), batch(ordinal), length)
            .expect("an in-batch predecessor resolves");
        let expected = JournalRecordHeader::successor(
            journal(),
            Some(match resolved.last() {
                Some(previous) => (previous, SpineRecord::Persisted(batch(ordinal - 1))),
                None => (&durable[1], SpineRecord::Persisted(record(2))),
            }),
            &(ordinal + 2).to_le_bytes(),
        )
        .unwrap();
        assert_eq!(decoded, expected);
        assert!(decoded
            .spine
            .iter()
            .all(|entry| entry.persisted().is_some()));
        resolved.push(decoded);
    }
    let (_, last) = &framed[2];
    let length = Some(last.len() as u64);
    assert_eq!(
        JournalRecordHeader::decode(last, journal(), batch(1), length),
        Err(JournalFrameDenial::Malformed),
        "an in-batch predecessor precedes the decoded record"
    );
}

#[test]
fn a_record_of_one_journal_never_decodes_under_another() {
    let commits = OrderedJournalName::relational_canonical_commits();
    let transitions = OrderedJournalName::relational_branch_transitions();
    for (owner, other) in [(commits, transitions), (transitions, commits)] {
        let mut head: Option<(JournalRecordHeader, PersistedRecordIdentity)> = None;
        for position in 1..=5_u64 {
            let payload = position.to_le_bytes();
            let header = JournalRecordHeader::successor(
                owner,
                head.as_ref()
                    .map(|(header, record)| (header, SpineRecord::Persisted(*record))),
                &payload,
            )
            .unwrap();
            let bytes = header.encode_record(&payload);
            let own = record(position);
            let length = Some(bytes.len() as u64);
            assert_eq!(
                JournalRecordHeader::decode(&bytes, owner, own, length).as_ref(),
                Ok(&header)
            );
            // Same position and payload in both journals: the name alone
            // separates them, for a whole record and for a header-only read.
            assert_eq!(
                JournalRecordHeader::decode(&bytes, other, own, length),
                Err(JournalFrameDenial::WrongJournal)
            );
            assert_eq!(
                JournalRecordHeader::decode(&bytes[..header.encoded_bytes()], other, own, None),
                Err(JournalFrameDenial::WrongJournal)
            );
            head = Some((header, own));
        }
    }
}
