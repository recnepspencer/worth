use super::*;
use worth_relational_storage::internal_port::storage::residency::region_image::{
    RegionHistoryImage, RelationalRegionImage, RelationalRegionImageKind,
};

#[test]
fn intact_member_with_forged_current_kind_cannot_serve_false_absence() {
    let fixture = region_with_history();
    let relation = fixture.relation;
    // The adjacency kind buckets now ride in head pages; forge one in the
    // merged head and reseal intact members around it.
    let mut head = super::head_metadata_tests::decode_head(&fixture);
    let bucket = head
        .adjacency_kinds
        .iter_mut()
        .find(|entry| !entry.kinds.is_empty())
        .unwrap();
    assert!(bucket.kinds.iter().any(|(_, ids)| ids.contains(&relation)));
    bucket.kinds[0].0 =
        worth_relational_contracts::internal_port::identity::data::primitives::KindId(u32::MAX);
    let (cell, source) = super::head_metadata_tests::cell_with_head(fixture, head);
    let failure = head_demand(&cell, 1 << 24).unwrap_err();
    assert_eq!(failure.cause, Cause::IntegrityMismatch);
    let reads = source.reads.load(Ordering::SeqCst);
    assert_eq!(full_demand(&cell, 1 << 24).unwrap_err(), failure);
    assert_eq!(source.reads.load(Ordering::SeqCst), reads);
}

#[test]
fn intact_history_cannot_omit_authoritative_kind_membership() {
    worth_relational_branch::internal_port::branch::root::capture::with_reconstruction_fixture_for_test(|fixture_lane| {
        let fixture = region_with_history();
        let mut cold = fixture.cold;
        let bytes = fixture.source.members.get(&cold.history).unwrap();
        let frame = RelationalRegionImage::decode(
            fixture_lane,
            &mut |_, _| Ok(()),
            bytes,
            cold.history,
            cold.partition_id,
            cold.schema_carrier_digest,
            RelationalRegionImageKind::History,
        )
        .unwrap();
        let mut history: RegionHistoryImage = rmp_serde::from_slice(frame.payload).unwrap();
        assert!(!history.relations[0].earlier.is_empty());
        history.relations[0].earlier.clear();
        let member = RelationalRegionImage::encode(
            fixture_lane,
            &mut |_, _| Ok(()),
            cold.partition_id,
            cold.schema_carrier_digest,
            RelationalRegionImageKind::History,
            &history,
        )
        .unwrap();
        cold.history = member.0;
        cold.source = Some(source_with_member(&fixture.source, member));
        let cell = RelationalRegionResidency::cold(cold).unwrap();
        assert!(head_demand(&cell, 1 << 24)
            .unwrap()
            .head_view()
            .relation(fixture.relation)
            .is_some());
        assert_eq!(
            full_demand(&cell, 1 << 24).unwrap_err().cause,
            Cause::IntegrityMismatch
        );
    })
}

fn source_with_member(
    source: &CountedSource,
    member: (RelationalDurableMemberLocator, Vec<u8>),
) -> Arc<CountedSource> {
    let mut members = source.members.clone();
    members.insert(member.0, member.1);
    Arc::new(CountedSource {
        members,
        reads: AtomicUsize::new(0),
        history_reads: AtomicUsize::new(0),
        history: source.history,
        corrupt: AtomicBool::new(false),
    })
}
