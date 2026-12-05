//! Valid member hashes do not authenticate derived kind caches, owned history,
//! current metadata, frontier coverage or head page content summaries:
//! corrupted heads refuse with sticky typed causes, summaries compose to the
//! leaf's canonical content digest, and a forged summary no longer composes.
use super::*;
use worth_relational_storage::internal_port::storage::residency::region_image::*;

#[test]
fn historical_projection_is_reconstructed_from_owned_record_history() {
    worth_relational_branch::internal_port::branch::root::capture::with_reconstruction_fixture_for_test(|fixture_lane| {
        let fixture = region_with_history();
        let frame = RelationalRegionImage::decode(
            fixture_lane,
            &mut |_, _| Ok(()),
            &fixture.source.members[&fixture.cold.history],
            fixture.cold.history,
            fixture.cold.partition_id,
            fixture.cold.schema_carrier_digest,
            RelationalRegionImageKind::History,
        )
        .unwrap();
        let mut history: RegionHistoryImage = rmp_serde::from_slice(frame.payload).unwrap();
        let mut head = super::head_metadata_tests::decode_head(&fixture);
        let claim = &mut history.kind_projection[0];
        let current = head
            .kind_projection
            .iter()
            .find(|current| current.relation == claim.relation)
            .unwrap();
        let removed = *claim.incoming.difference(&current.incoming).next().unwrap();
        claim.incoming.remove(&removed);
        let cache = history
            .reverse_adjacency_kinds
            .iter_mut()
            .find(|entry| entry.slot == removed as u64)
            .unwrap();
        for (_, relations) in &mut cache.kinds {
            relations.retain(|relation| *relation != claim.relation);
        }
        cache.kinds.retain(|(_, relations)| !relations.is_empty());
        head.history_kind_projection = history.kind_projection.clone();
        let paged = worth_relational_storage::internal_port::storage::residency::head_page_members::encode_paged_head(
            fixture_lane,
            &mut |_, _| Ok(()),
            fixture.cold.partition_id,
            fixture.cold.schema_carrier_digest,
            head,
            &Default::default(),
        )
        .unwrap();
        let head_member = paged.summary;
        let member = RelationalRegionImage::encode(
            fixture_lane,
            &mut |_, _| Ok(()),
            fixture.cold.partition_id,
            fixture.cold.schema_carrier_digest,
            RelationalRegionImageKind::History,
            &history,
        )
        .unwrap();
        let mut cold = fixture.cold.clone();
        cold.kind_authority.history = worth_relational_storage::internal_port::storage::residency::kind_commitment::digest_controlled(
            fixture_lane,
            &history.kind_projection,
            &mut |_, _| Ok(()),
        )
        .unwrap();
        // Even a rehashed projection and matching cache cannot replace owned arena
        // history. The canonical root separately prevents replacing peer authority.
        let mut members = fixture.source.members.clone();
        members.insert(head_member.0, head_member.1);
        members.extend(paged.pages);
        members.insert(member.0, member.1);
        cold.head = head_member.0;
        cold.head_pages = Arc::new(paged.roster);
        cold.history = member.0;
        let source = Arc::new(CountedSource {
            members,
            reads: AtomicUsize::new(0),
            history_reads: AtomicUsize::new(0),
            history: cold.history,
            corrupt: AtomicBool::new(false),
        });
        cold.source = Some(source.clone());
        let cell = RelationalRegionResidency::cold(cold).unwrap();
        head_demand(&cell, 1 << 24).unwrap();
        assert_eq!(source.history_reads.load(Ordering::SeqCst), 0);
        assert_integrity_refusal(full_demand(&cell, 1 << 24).unwrap_err());
    })
}

fn assert_integrity_refusal(
    failure: worth_relational_contracts::internal_port::storage::data::storage_unavailable::RelationalStorageUnavailable,
) {
    assert!(
        failure.cause == Cause::IntegrityMismatch
            && matches!(failure.subject, RelationalStorageSubject::Region(_))
    );
}

#[test]
fn tampered_carried_kind_commitment_is_refused_during_cold_restore() {
    let fixture = region_with_history();
    let mut cold = fixture.cold.clone();
    let mut history = *cold.kind_authority.history.bytes();
    history[0] ^= 1;
    cold.kind_authority.history =
        worth_foundational_identities::facade::CanonicalDigestId::new(history);
    let cell = RelationalRegionResidency::cold(cold).unwrap();
    let failure = head_demand(&cell, 1 << 24).unwrap_err();
    assert_eq!(failure.cause, Cause::IntegrityMismatch);
}

#[test]
fn carried_live_counts_are_checked_against_admitted_member_rows() {
    for full in [false, true] {
        let fixture = region_with_history();
        let mut cold = fixture.cold.clone();
        cold.live_counts.entities += 1;
        let cell = RelationalRegionResidency::cold(cold).unwrap();
        let failure = if full {
            full_demand(&cell, 1 << 24).unwrap_err()
        } else {
            head_demand(&cell, 1 << 24).unwrap_err()
        };
        assert_integrity_refusal(failure);
    }
}

#[test]
fn carried_directory_is_checked_against_admitted_member_rows() {
    let fixture = region_with_history();
    let mut cold = fixture.cold.clone();
    Arc::make_mut(&mut cold.directory).entities.digest[0] ^= 1;
    let cell = RelationalRegionResidency::cold(cold).unwrap();
    assert_integrity_refusal(head_demand(&cell, 1 << 24).unwrap_err());
}

fn composed(
    fixture: &RegionFixture,
    roster: &worth_relational_storage::internal_port::storage::data::region_head_pages::RegionHeadPageRoster,
) -> [u8; 32] {
    worth_relational_storage::internal_port::storage::overlay::partition_content::page_content::roster_digest(
        fixture.cold.partition_id,
        roster,
    )
    .unwrap()
}

#[test]
fn head_page_summaries_compose_to_the_whole_region_content_digest() {
    let fixture = region_with_history();
    assert!(
        fixture.cold.head_pages.pages.len() > 1,
        "the fixture spans several head pages"
    );
    assert_eq!(
        composed(&fixture, &fixture.cold.head_pages),
        fixture.expected_digest
    );
}

#[test]
fn a_forged_head_page_summary_no_longer_composes_to_the_leaf() {
    let fixture = region_with_history();
    let mut roster = (*fixture.cold.head_pages).clone();
    let page = roster
        .pages
        .iter_mut()
        .find(|page| page.content.records.is_some())
        .unwrap();
    page.content.records.as_mut().unwrap().digest[0] ^= 1;
    assert_ne!(composed(&fixture, &roster), fixture.expected_digest);
    let mut roster = (*fixture.cold.head_pages).clone();
    roster.pages[0].content.live ^= 1;
    assert_ne!(composed(&fixture, &roster), fixture.expected_digest);
    let mut roster = (*fixture.cold.head_pages).clone();
    roster.pages.pop();
    assert_ne!(composed(&fixture, &roster), fixture.expected_digest);
}

#[derive(Clone, Copy, Debug)]
enum Tamper {
    MissingCurrent,
    ChangedCurrent,
    ExtraFrontier,
}

#[test]
fn malformed_current_metadata_and_frontier_coverage_are_sticky_typed_refusals() {
    for tamper in [
        Tamper::MissingCurrent,
        Tamper::ChangedCurrent,
        Tamper::ExtraFrontier,
    ] {
        let fixture = region_with_history();
        let mut head = super::head_metadata_tests::decode_head(&fixture);
        match tamper {
            Tamper::MissingCurrent => head.partition.entity_arena.metadata_history[0].clear(),
            Tamper::ChangedCurrent => {
                head.partition.entity_arena.metadata_history[0][0].generation ^= 1
            }
            Tamper::ExtraFrontier => {
                // A frontier for a slot with no row, inside a page that holds
                // rows, so the paged head still encodes and readmission must
                // refuse the coverage mismatch itself.
                let mut wire = serde_json::to_value(&head.history_frontiers).unwrap();
                let entries = wire["entities"].as_array_mut().unwrap();
                let slots: Vec<u64> = entries
                    .iter()
                    .map(|entry| entry[0].as_u64().unwrap())
                    .collect();
                let first = slots[0] - slots[0] % 32;
                let free = (first..first + 32)
                    .find(|slot| !slots.contains(slot))
                    .unwrap();
                let mut extra = entries[0].clone();
                extra[0] = serde_json::Value::from(free);
                let at = slots
                    .iter()
                    .position(|slot| *slot > free)
                    .unwrap_or(slots.len());
                entries.insert(at, extra);
                head.history_frontiers = serde_json::from_value(wire).unwrap();
            }
        }
        let (cell, source) = super::head_metadata_tests::cell_with_head(fixture, head);
        let first = head_demand(&cell, 1 << 24).unwrap_err();
        assert_eq!(first.cause, Cause::Damaged, "{tamper:?}");
        assert!(matches!(first.subject, RelationalStorageSubject::Region(_)));
        let reads = source.reads.load(Ordering::SeqCst);
        assert_eq!(
            full_demand(&cell, 1 << 24).unwrap_err(),
            first,
            "{tamper:?}"
        );
        assert_eq!(source.reads.load(Ordering::SeqCst), reads);
        assert_eq!(cell.leases.load(Ordering::SeqCst), 0);
    }
}

#[test]
fn the_head_historical_projection_is_authenticated_without_a_history_read() {
    let fixture = region_with_history();
    let mut head = super::head_metadata_tests::decode_head(&fixture);
    head.history_kind_projection[0].kind = KindId(999);
    let (cell, source) = super::head_metadata_tests::cell_with_head(fixture, head);
    let failure = head_demand(&cell, 1 << 24).unwrap_err();
    assert_eq!(failure.cause, Cause::IntegrityMismatch);
    assert!(matches!(
        failure.subject,
        RelationalStorageSubject::Region(_)
    ));
    let reads = source.reads.load(Ordering::SeqCst);
    assert_eq!(full_demand(&cell, 1 << 24).unwrap_err(), failure);
    assert_eq!(source.reads.load(Ordering::SeqCst), reads);
    assert_eq!(source.history_reads.load(Ordering::SeqCst), 0);
    assert_eq!(cell.leases.load(Ordering::SeqCst), 0);
}
