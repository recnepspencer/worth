#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "tests assert on fixed fixtures; a panic is the failure report"
)]

mod suite {
    mod application_domain;
    mod scope_keys;
}

use proptest::prelude::*;

use sha2::{Digest, Sha256};
use worth_id::{
    derive, name_id, CanonicalUniqueVec, CommitId, Derivation, Domain, EntityId, Error, HomeId,
    HomeIncarnation, HomeIncarnationFence, LinearResource, NonEmpty, ScopeKey, Stamp, SystemTable,
    TableId, TerminalState,
};

/// SHA-256 of `parts` concatenated: the oracle the derivation tests compare against.
fn sha256(parts: &[&[u8]]) -> [u8; 32] {
    parts
        .iter()
        .fold(Sha256::new(), |hash, part| hash.chain_update(part))
        .finalize()
        .into()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn entity_id_bytes_round_trip(table: u32, slot: u64, generation: u32) {
        let id = EntityId::new(TableId::new(table), slot, generation);
        prop_assert_eq!(EntityId::from_le_bytes(id.to_le_bytes()), id);
    }

    #[test]
    fn canonical_vec_admits_exactly_what_from_unsorted_produces(items: Vec<u16>) {
        let canonical = CanonicalUniqueVec::from_unsorted(items.clone());
        let readmitted = CanonicalUniqueVec::try_from_canonical(canonical.clone().into_vec());
        prop_assert_eq!(readmitted, Ok(canonical.clone()));
        let sorted_unique = items.windows(2).all(|pair| pair[0] < pair[1]);
        prop_assert_eq!(CanonicalUniqueVec::try_from_canonical(items).is_ok(), sorted_unique);
    }

    #[test]
    fn derived_table_ids_avoid_zero_and_the_reserved_band(name: String) {
        let table = TableId::derive(&name);
        prop_assert!(table > TableId::new(0) && table <= TableId::MAX_DERIVED);
        prop_assert!(SystemTable::of(table).is_none_or(|system| !system.reserved()));
    }

    #[test]
    fn derived_slots_keep_the_top_bit_clear(key: Vec<u8>) {
        for domain in Domain::ALL {
            prop_assert_eq!(domain.slot(&key) >> 63, 0);
        }
    }

    #[test]
    fn framed_fields_never_shift_bytes_between_each_other(left: Vec<u8>, right: Vec<u8>, cut: usize) {
        let joined = [left.as_slice(), right.as_slice()].concat();
        let cut = cut % (joined.len() + 1);
        let (head, tail) = joined.split_at(cut);
        let same_split = head == left.as_slice();
        prop_assert_eq!(
            derive(Domain::Unique, &[&left, &right]) == derive(Domain::Unique, &[head, tail]),
            same_split
        );
    }
}

#[test]
fn later_epoch_dominates_every_sequence_of_an_earlier_epoch() {
    let mut late = Stamp::ZERO;
    for _ in 0..5 {
        late = late.next_commit().unwrap();
    }
    let next_epoch = Stamp::ZERO.first_of_next_epoch().unwrap();
    assert!(next_epoch > late);
}

#[test]
fn fence_refuses_foreign_home_and_superseded_incarnation() {
    let home = HomeId::from_bytes([1; 16]);
    let old = HomeIncarnationFence::new(home, HomeIncarnation::new(4));
    let current = old.successor().unwrap();
    assert_eq!(current.admit(current), Ok(()));
    assert_eq!(
        current.admit(old),
        Err(Error::StaleIncarnation {
            current: HomeIncarnation::new(5),
            presented: HomeIncarnation::new(4),
        })
    );
    let foreign = HomeIncarnationFence::new(HomeId::from_bytes([2; 16]), HomeIncarnation::new(5));
    assert!(matches!(
        current.admit(foreign),
        Err(Error::ForeignHome { .. })
    ));
}

#[test]
fn exhausted_counters_refuse_instead_of_wrapping() {
    let last = EntityId::new(TableId::new(0), 0, u32::MAX);
    assert_eq!(last.next_generation(), None);
    let fence =
        HomeIncarnationFence::new(HomeId::from_bytes([0; 16]), HomeIncarnation::new(u64::MAX));
    assert_eq!(fence.successor(), Err(Error::CounterExhausted));
}

#[test]
fn non_empty_refuses_empty_vectors() {
    assert_eq!(NonEmpty::<u8>::try_from_vec(Vec::new()), Err(Error::Empty));
    assert_eq!(*NonEmpty::new(1, vec![2, 3]).last(), 3);
}

#[test]
fn canonical_vec_insert_and_remove_keep_order() {
    let mut set = CanonicalUniqueVec::default();
    assert!(set.insert(5));
    assert!(set.insert(1));
    assert!(!set.insert(5));
    assert!(set.remove(&1));
    assert!(!set.remove(&1));
    assert_eq!(set.as_slice(), &[5]);
}

#[test]
fn linear_resource_returns_itself_on_refused_termination() {
    #[derive(Debug)]
    enum Ending {
        Settled,
    }
    impl TerminalState for Ending {
        fn label(&self) -> &'static str {
            "settled"
        }
    }
    let resource = LinearResource::<u32, Ending>::new(9);
    let (resource, reason) = resource.try_terminate(|_| Err("not yet")).unwrap_err();
    assert_eq!(reason, "not yet");
    let receipt = resource.terminate(Ending::Settled);
    assert_eq!((*receipt.id(), receipt.label()), (9, "settled"));
}

#[test]
fn band_matching_is_exact_prefix() {
    assert!(worth_id::package_in_band("worth-value", &["worth-"]));
    assert!(!worth_id::package_in_band("worthless", &["worth-"]));
    assert!(!worth_id::package_in_band("worth-value", &[""]));
}

#[test]
fn commit_id_is_a_pure_function_of_parents_and_delta() {
    let root = CommitId::derive(&[], [1; 32]);
    let child = CommitId::derive(&[root], [2; 32]);
    assert_eq!(child, CommitId::derive(&[root], [2; 32]));
    assert_ne!(child, CommitId::derive(&[root], [3; 32]));
    let other = CommitId::derive(&[], [9; 32]);
    let merge = CommitId::derive(&[root, other], [4; 32]);
    assert_ne!(
        merge,
        CommitId::derive(&[other, root], [4; 32]),
        "parent order is part of identity"
    );
}

#[test]
fn commit_id_hashes_its_label_parent_count_parents_and_delta() {
    let parent = CommitId::from_bytes([5; 32]);
    let expected = sha256(&[
        b"worth.commit.v1\0",
        &1u64.to_le_bytes(),
        &[5; 32],
        &[6; 32],
    ]);
    assert_eq!(CommitId::derive(&[parent], [6; 32]).to_bytes(), expected);
}

#[test]
fn derivation_frames_each_field_after_the_terminated_label() {
    let expected = sha256(&[
        b"worth.unique.v1\0",
        &2u64.to_le_bytes(),
        b"ab",
        &0u64.to_le_bytes(),
        &3u64.to_le_bytes(),
        b"xyz",
    ]);
    assert_eq!(derive(Domain::Unique, &[b"ab", b"", b"xyz"]), expected);
    let streamed = Derivation::new(Domain::Unique)
        .framed(b"ab")
        .framed(b"")
        .framed(b"xyz")
        .finish();
    assert_eq!(streamed, expected);
}

/// Every label is part of the identities derived under it, many of them
/// persisted, so the table pins each spelling: a respelled label is a
/// format change, never a cleanup.
const LABELS: [&str; Domain::ALL.len()] = [
    "worth.commit.v1",
    "worth.relational.commit",
    "worth.table.v1",
    "worth.name.v1",
    "worth.aspect.v1",
    "worth.relational.slot",
    "worth.unique.v1",
    "worth.relational.unique",
    "worth.set-member.v1",
    "worth.occurrence.v1",
    "worth.persistent-name.v1",
    "worth.relational.posture",
    "worth.relational.disclosure_basis",
    "worth.relational.fence_rank",
    "worth.relational.owner-cluster",
    "worth.relational.expectations",
    "worth.relational.keyed_run",
    "worth.query.review-key.v1",
    "worth.relational.keyed_receipt",
    "worth.memo.v1",
    "worth.relational.effect_payload",
    "worth.merge.plan.v1",
    "worth.relational.page",
    "worth.expr.program.v1",
    "worth.principal.v1",
    "worth.grant.v1",
    "worth.record.v1",
    "worth.nonce.v1",
    "worth.home-entity.v1",
    "worth.volatile-entity.v1",
    "worth.action.v1",
    "worth.cursor.v1",
    "worth.reveal.v1",
    "worth.secret.digest.v1",
    "worth.secret.key-wrap.v1",
    "worth.relational.declarations.v1",
    "worth.invariant-set.v1",
    "worth.action-plan.v1",
    "worth.http.key.v1",
    "worth.http.request.v1",
    "worth.http.representation.v1",
    "worth.recovery.page.v1",
    "worth.recovery.part.v1",
    "worth.recovery.inventory.v1",
    "worth.recovery.base.v1",
    "worth.recovery.lineage.v1",
    "worth.recovery.range.v1",
    "worth.audit.start.v1",
    "worth.audit.record.v1",
    "worth.audit.link.v1",
    "worth.audit.anchor.v1",
    "worth.cluster.genesis.v1",
    "worth.keyed-entity.v1",
    "worth.keyed-class-child.v1",
    "worth.sso.signing-key.v1",
    "worth.application.v1",
    "worth.relational.name_scope",
];

#[test]
fn domain_labels_are_pinned_distinct_and_separate_digests() {
    let labels: Vec<_> = Domain::ALL.iter().map(|d| d.label()).collect();
    assert_eq!(labels, LABELS, "a label was respelled");
    let distinct: std::collections::BTreeSet<_> = labels.iter().collect();
    assert_eq!(distinct.len(), Domain::ALL.len(), "every label is distinct");
    for label in labels {
        assert!(label.starts_with("worth."), "{label}");
        assert!(label.bytes().all(|byte| byte.is_ascii_graphic()), "{label}");
    }
    let digests: std::collections::BTreeSet<_> = Domain::ALL
        .iter()
        .map(|domain| derive(*domain, &[b"key"]))
        .collect();
    assert_eq!(
        digests.len(),
        Domain::ALL.len(),
        "one input, one digest per domain"
    );
}

#[test]
fn host_system_tables_keep_the_ids_their_names_derive() {
    let named = [
        (SystemTable::HostRecords, "worth.host.record"),
        (SystemTable::HostGrants, "worth.host.grant"),
        (SystemTable::HostPrincipals, "worth.host.principal"),
        (SystemTable::HostSchedules, "worth.host.schedule.name"),
    ];
    for (system, name) in named {
        assert_eq!(
            system.table(),
            TableId::new(name_id("table", name)),
            "{name}"
        );
        assert!(!system.reserved());
    }
    for system in SystemTable::ALL {
        assert_eq!(SystemTable::of(system.table()), Some(system));
    }
    assert_eq!(SystemTable::of(TableId::MAX_DERIVED), None);
}

#[test]
fn table_and_slot_derivations_read_the_digest_little_endian() {
    let table = sha256(&[b"worth.table.v1\0", &5u64.to_le_bytes(), b"order"]);
    let word = u32::from_le_bytes([table[0], table[1], table[2], table[3]]);
    assert_eq!(
        TableId::derive("order"),
        TableId::new(word % (u32::MAX - 4) + 1)
    );
    assert_ne!(TableId::derive("order"), TableId::derive("orders"));
    let slot = sha256(&[b"worth.principal.v1\0", &5u64.to_le_bytes(), b"alice"]);
    let word = u64::from_le_bytes(slot[..8].try_into().unwrap());
    assert_eq!(Domain::Principal.slot(b"alice"), word >> 1);
}

#[test]
fn a_keyed_row_handle_is_its_table_scope_and_framed_key_digest() {
    let table = TableId::new(9);
    let digest = sha256(&[
        b"worth.keyed-entity.v1\0",
        &9u32.to_le_bytes(),
        &4u64.to_le_bytes(),
        &2u64.to_le_bytes(),
        b"ab",
    ]);
    let word = u64::from_le_bytes(digest[..8].try_into().unwrap());
    let keyed = EntityId::keyed(table, ScopeKey::__from_raw_storage(4), b"ab");
    assert_eq!(keyed, EntityId::new(table, word >> 1, 0));
    let others = [
        EntityId::keyed(TableId::new(10), ScopeKey::__from_raw_storage(4), b"ab"),
        EntityId::keyed(table, ScopeKey::__from_raw_storage(5), b"ab"),
        EntityId::keyed(table, ScopeKey::__from_raw_storage(4), b"abc"),
        EntityId::new(table, Domain::Slot.slot(b"ab"), 0),
    ];
    for other in others {
        assert_ne!(keyed.slot(), other.slot(), "{other:?}");
    }
}

#[test]
fn archive_prefix_matches_little_endian_sha256_vectors() {
    use worth_id::{AuditStream, CommitSeq, HomeId, RecoveryEpoch, Stamp};
    let stream = AuditStream::new(HomeId::from_bytes([1; 16]), [2; 32], [3; 32]);
    let initial = stream.start([4; 32], 0x0102_0304_0506_0708);
    assert_eq!(
        initial,
        [
            221, 216, 186, 148, 79, 81, 35, 60, 10, 37, 109, 228, 246, 15, 162, 130, 209, 202, 22,
            38, 187, 253, 108, 178, 170, 194, 118, 14, 42, 10, 13, 143
        ]
    );
    let stamp = Stamp::new(
        RecoveryEpoch::new(0x0102_0304),
        CommitSeq::new(0x0102_0304_0506_0709),
    );
    assert_eq!(
        stream.link(initial, stamp, 1, b"a\0bc"),
        [
            180, 143, 175, 241, 145, 90, 234, 125, 81, 191, 254, 7, 43, 185, 59, 230, 91, 225, 63,
            22, 56, 18, 79, 136, 54, 228, 170, 50, 40, 153, 28, 140
        ]
    );
}

#[test]
fn encode_hex_formats_every_byte_as_two_lowercase_hex_digits() {
    assert_eq!(worth_id::encode_hex(&[]), "");
    assert_eq!(
        worth_id::encode_hex(&[0x00, 0x09, 0x0a, 0x1f, 0xfe, 0xff]),
        "00090a1ffeff"
    );
}
