//! A strictly increasing roster is admitted without its sorted copy but is
//! charged that copy, so a bounded decode admits exactly as an unordered one.
use super::decode_storage::{BoundedDecodeStorage, PhysicalRecoveryDecodeStorage};
use super::*;

#[derive(Default)]
struct Charges(Vec<u64>);

impl PhysicalRecoveryDecodeStorage for Charges {
    type Denial = ();
    fn admit_allocation(&mut self, bytes: u64) -> Result<(), ()> {
        self.0.push(bytes);
        Ok(())
    }
}

fn record(ordinal: u64) -> PersistedRecordIdentity {
    PersistedRecordIdentity::new([7; 16], ordinal).unwrap()
}

fn built(
    records: Vec<PersistedRecordIdentity>,
    storage: &mut impl PhysicalRecoveryDecodeStorage,
) -> bool {
    let root = PersistedPhysicalRecoveryRootState::new(4096, 1, 32, vec![], None, None).unwrap();
    let authority = PhysicalGenerationAuthority::for_canonical_physical_format();
    let page = authority
        .page_cell(
            PhysicalSegmentId::from_raw(1).unwrap(),
            PhysicalPageId::from_raw(2).unwrap(),
        )
        .with_page_generation(PhysicalGeneration::from_raw(3).unwrap());
    let coordinate = RecordFrameCoordinate::new(
        RecordArtifactFile::Segment {
            segment: 1,
            generation: 1,
        },
        0,
        4,
    )
    .unwrap();
    let subject = PersistedPhysicalDataFrameSubject::InlinePage(page);
    let frame = PersistedPhysicalRecoveryFrame::new(subject, coordinate, b"page").unwrap();
    PersistedPhysicalRecoveryProjection::new_with_operation_in_storage(
        11,
        root,
        records,
        vec![frame],
        vec![],
        vec![],
        vec![],
        PersistedPhysicalRecoveryOperation::None,
        vec![],
        storage,
    )
    .is_ok()
}

#[test]
fn an_ordered_roster_is_charged_exactly_as_an_unordered_one() {
    let (mut ordered, mut unordered) = (Charges::default(), Charges::default());
    assert!(built((1..=6).map(record).collect(), &mut ordered));
    assert!(built(
        [4, 1, 6, 2, 5, 3].map(record).to_vec(),
        &mut unordered
    ));
    assert_eq!(ordered.0, unordered.0);
    assert!(!built(
        [1, 2, 2].map(record).to_vec(),
        &mut Charges::default()
    ));
    assert!(!built(
        [3, 1, 3].map(record).to_vec(),
        &mut Charges::default()
    ));
}

/// The bounded budget that admits an unordered roster admits the ordered one
/// and refuses both one byte short.
#[test]
fn an_ordered_roster_refuses_at_the_same_budget_edge() {
    let mut unordered = Charges::default();
    assert!(built([3, 1, 2].map(record).to_vec(), &mut unordered));
    let budget = unordered.0.iter().sum::<u64>();
    for (records, admitted) in [([1, 2, 3], true), ([3, 1, 2], true)] {
        let records = records.map(record).to_vec();
        assert_eq!(
            built(records.clone(), &mut BoundedDecodeStorage::new(budget)),
            admitted
        );
        assert!(!built(records, &mut BoundedDecodeStorage::new(budget - 1)));
    }
}
