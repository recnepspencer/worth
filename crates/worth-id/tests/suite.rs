#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "tests assert on fixed fixtures; a panic is the failure report"
)]

use proptest::prelude::*;

use worth_id::{
    CanonicalUniqueVec, EntityId, Error, HomeId, HomeIncarnation, HomeIncarnationFence,
    LinearResource, NonEmpty, Stamp, TableId, TerminalState,
};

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
    use worth_id::CommitId;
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
