//! Current metadata is authenticated and sufficient for an append, not history;
//! `REG10` head pages serve one slot exactly, the summary pins its pages, and
//! each page alone recomputes its roster content summary.
use worth_relational_storage::internal_port::storage::substrate::record_arena::arena::slot_lifecycle::metadata::RecordArenaFixturePort as _;
use super::*;
use worth_relational_storage::internal_port::storage::residency::chunked::slot_range::SlotDomain;
use worth_relational_storage::internal_port::storage::residency::slot_lease::ResidentRegionSlot;
use worth_relational_storage::internal_port::storage::residency::RelationalRegionHeadView;
use worth_relational_storage::internal_port::storage::residency::region_image::{RegionHeadImage, RegionHistoryImage, RelationalRegionImage, RelationalRegionImageKind};

#[test]
fn head_contains_current_metadata_and_history_contains_only_earlier_versions() {
    worth_relational_branch::internal_port::branch::root::capture::with_reconstruction_fixture_for_test(|fixture_lane| {
        let fixture = region_with_history();
        let head = decode_head(&fixture);
        let head_rows = &head.partition.entity_arena.metadata_history[0];
        assert_eq!(
            head_rows.len(),
            1,
            "one current metadata version belongs in Head"
        );
        let bytes = fixture.source.members.get(&fixture.cold.history).unwrap();
        let frame = RelationalRegionImage::decode(
            fixture_lane,
            &mut |_, _| Ok(()),
            bytes,
            fixture.cold.history,
            fixture.cold.partition_id,
            fixture.cold.schema_carrier_digest,
            RelationalRegionImageKind::History,
        )
        .unwrap();
        let history: RegionHistoryImage = rmp_serde::from_slice(frame.payload).unwrap();
        assert_eq!(
            history.entities[0].earlier.len() + head_rows.len(),
            fixture.expected_history
        );
        assert!(
            history.entities[0].earlier.last().unwrap().effective_at < head_rows[0].effective_at
        );
        assert!(
            !history.relations[0].earlier.is_empty(),
            "fixture has real earlier endpoint versions"
        );
        assert_eq!(
            fixture.source.reads.load(Ordering::SeqCst),
            0,
            "inspect producer bytes without warming the receiver"
        );
    })
}

#[test]
fn a_head_append_matches_a_separately_recomputed_full_history_root() {
    worth_relational_branch::internal_port::branch::root::capture::with_reconstruction_fixture_for_test(|fixture_lane| {
        let fixture = region_with_history();
        let backing = worth_harness::facade::execution_fixture::serial_request();
        let execution = &worth_execution::ExecutionRequest::serial(&backing);
        let head = fixture
            .cold
            .read_head(fixture.cold.source.as_ref().unwrap(), execution, 1 << 24)
            .unwrap();
        let symbols = fixture.cold.symbols.interner_snapshot();
        let slot = fixture.entity.slot_index();
        let mut written_head = head.partition.clone();
        let extra = written_head
            .entity_arena
            .get_slot(slot)
            .unwrap()
            .extra()
            .clone();
        let version = worth_relational_contracts::internal_port::identity::data::primitives::VersionId(1_000);
        written_head
            .entity_arena
            .apply_extra_update_for_test(slot, extra.clone(), version)
            .expect("fixture slot is materialized");
        let physical = written_head.entity_arena.physical_index(slot).unwrap();
        let baseline = &head.partition.entity_arena.history_prefixes[physical]
            .as_ref()
            .unwrap()
            .history_opening;
        let carried = &written_head.entity_arena.history_prefixes[physical]
            .as_ref()
            .unwrap()
            .history_opening;
        assert_eq!(
            baseline.id(),
            carried.id(),
            "appending keeps the prefix's original opening"
        );
        let mut journal = worth_relational_storage::internal_port::storage::overlay::partition::PartitionMutationJournal::default();
        journal.entity_slots.insert(slot);
        let (appended, _) = PartitionContentCommitment::maintain(
            &written_head,
            &symbols,
            (head.commitment.as_ref().unwrap(), &head.partition, &journal),
        )
        .unwrap();
        let (advanced, _) = appended
            .history_frontiers(fixture_lane, execution, &written_head)
            .unwrap()
            .into_arenas();
        let (_, advanced) = advanced
            .into_iter()
            .find(|(logical, _)| *logical == slot as u64)
            .unwrap();
        assert_ne!(
            &carried.frontier, &advanced,
            "the current commitment advances independently of its cold baseline"
        );
        assert_eq!(
            written_head
                .entity_arena
                .metadata_history_at(slot)
                .unwrap()
                .len(),
            2,
            "only the old current row and the appended row are resident"
        );
        assert_eq!(
            fixture.source.history_reads.load(Ordering::SeqCst),
            0,
            "retiring and appending under the carried frontier loads no history"
        );

        let full = fixture
            .cold
            .read_full(
                fixture.cold.source.as_ref().unwrap(),
                &head,
                execution,
                1 << 24,
            )
            .unwrap();
        let mut written_full = full.partition.clone();
        written_full
            .entity_arena
            .apply_extra_update_for_test(slot, extra, version)
            .expect("fixture slot is materialized");
        let (oracle, _) = PartitionContentCommitment::capture(
            fixture_lane,
            &worth_execution::ExecutionRequest::serial(
                &worth_harness::facade::execution_fixture::serial_request(),
            ),
            &written_full,
            &symbols,
        )
        .unwrap();
        assert_eq!(
            appended.digest(fixture.entity.partition_id),
            oracle.digest(fixture.entity.partition_id)
        );
        assert_eq!(
            written_full
                .entity_arena
                .metadata_history_at(slot)
                .unwrap()
                .len(),
            fixture.expected_history + 1
        );
    })
}

pub(super) fn decode_head(fixture: &RegionFixture) -> RegionHeadImage {
    worth_relational_branch::internal_port::branch::root::capture::with_reconstruction_fixture_for_test(|fixture_lane| {
        let bytes = fixture.source.members.get(&fixture.cold.head).unwrap();
        let frame = RelationalRegionImage::decode(
            fixture_lane,
            &mut |_, _| Ok(()),
            bytes,
            fixture.cold.head,
            fixture.cold.partition_id,
            fixture.cold.schema_carrier_digest,
            RelationalRegionImageKind::Head,
        )
        .unwrap();
        let mut head: RegionHeadImage = rmp_serde::from_slice(frame.payload).unwrap();
        let pages = fixture.cold.head_pages.pages.iter().map(|reference| {
            worth_relational_storage::internal_port::storage::residency::head_page_members::decode_head_page(
                fixture_lane,
                &mut |_, _| Ok(()),
                fixture.source.members.get(&reference.locator).unwrap(),
                reference,
                fixture.cold.partition_id,
                fixture.cold.schema_carrier_digest,
            )
            .unwrap()
        });
        let mut pages = pages.collect::<Vec<_>>();
        worth_relational_storage::internal_port::storage::data::region_head_pages::slot_facts::merge_facts(&mut head, &mut pages).unwrap();
        worth_relational_storage::internal_port::storage::data::region_head_pages::split::merge_head_pages(
            &mut head.partition,
            pages,
        )
        .unwrap();
        head
    })
}

pub(super) fn cell_with_head(
    fixture: RegionFixture,
    head: RegionHeadImage,
) -> (Arc<RelationalRegionResidency>, Arc<CountedSource>) {
    worth_relational_branch::internal_port::branch::root::capture::with_reconstruction_fixture_for_test(|fixture_lane| {
        let mut cold = fixture.cold;
        let paged = worth_relational_storage::internal_port::storage::residency::head_page_members::encode_paged_head(
            fixture_lane,
            &mut |_, _| Ok(()),
            cold.partition_id,
            cold.schema_carrier_digest,
            head,
            &Default::default(),
        )
        .unwrap();
        let locator = paged.summary.0;
        let mut members = fixture.source.members.clone();
        members.insert(paged.summary.0, paged.summary.1);
        members.extend(paged.pages);
        cold.head_pages = Arc::new(paged.roster);
        let source = Arc::new(CountedSource {
            members,
            history: cold.history,
            reads: AtomicUsize::new(0),
            history_reads: AtomicUsize::new(0),
            corrupt: AtomicBool::new(false),
        });
        cold.head = locator;
        cold.source = Some(source.clone());
        (RelationalRegionResidency::cold(cold).unwrap(), source)
    })
}

/// One slot read through the leaf's page roster, counting member reads.
fn read_one_slot(
    fixture: &RegionFixture,
    domain: SlotDomain,
    slot: u64,
) -> (Option<ResidentRegionSlot>, usize) {
    let host = worth_harness::facade::execution_fixture::serial_request();
    let execution = worth_execution::ExecutionRequest::serial(&host);
    let source: Arc<dyn RelationalDurableColdSource> = fixture.source.clone();
    let page = fixture
        .cold
        .head_pages
        .page_for(domain, slot)
        .expect("the slot has a page");
    let before = fixture.source.reads.load(Ordering::SeqCst);
    let read = fixture
        .cold
        .read_slot(&source, page, slot, &execution, 1 << 24)
        .unwrap();
    (read, fixture.source.reads.load(Ordering::SeqCst) - before)
}

#[test]
fn a_slot_read_decodes_one_page_row_matching_the_whole_head() {
    let fixture = region_with_history();
    let registry = fixture.cold.schema.registry();
    let (entity, reads) = read_one_slot(
        &fixture,
        SlotDomain::Entity,
        fixture.entity.slot_index() as u64,
    );
    let entity = entity.expect("the page holds the entity row");
    assert_eq!(reads, 1, "one page member");
    assert_eq!(
        entity.partition.entity_arena.slot_count(),
        1,
        "only the demanded row"
    );
    let (relation, _) = read_one_slot(
        &fixture,
        SlotDomain::Relation,
        fixture.relation.slot_index() as u64,
    );
    let relation = relation.expect("the page holds the relation row");
    let whole = head_demand(&fixture.cell, 1 << 24).unwrap();
    let warm_entity = whole.head_view().entity_record(registry, fixture.entity);
    assert!(warm_entity.is_some());
    assert_eq!(
        RelationalRegionHeadView::from_owned_partition(&entity.partition)
            .entity_record(registry, fixture.entity),
        warm_entity,
        "cold slot and warm head agree on the entity"
    );
    assert_eq!(
        RelationalRegionHeadView::from_owned_partition(&relation.partition)
            .relation_record(registry, fixture.relation),
        whole
            .head_view()
            .relation_record(registry, fixture.relation),
        "cold slot and warm head agree on the relation"
    );
}

#[test]
fn an_unpaged_slot_is_absent_and_a_foreign_or_misattested_page_is_refused() {
    let fixture = region_with_history();
    let host = worth_harness::facade::execution_fixture::serial_request();
    let execution = worth_execution::ExecutionRequest::serial(&host);
    let source: Arc<dyn RelationalDurableColdSource> = fixture.source.clone();
    let slot = fixture.entity.slot_index() as u64;
    let roster = &fixture.cold.head_pages;
    assert!(
        roster
            .page_for(SlotDomain::Entity, (slot + 1) << 20)
            .is_none(),
        "the roster authenticates absence without a read"
    );
    let mut relocated = *roster.page_for(SlotDomain::Entity, slot).unwrap();
    relocated.first_slot += 1 << 20;
    let refused = fixture
        .cold
        .read_slot(
            &source,
            &relocated,
            relocated.first_slot,
            &execution,
            1 << 24,
        )
        .unwrap_err();
    assert!(matches!(
        refused,
        RelationalResidencyDemandFailure::StorageUnavailable(failure) if failure.cause == Cause::Damaged
    ));
    // The entity page's own locator, paired with another page's summary: its
    // bytes hash to the locator, but its rows do not recompute the summary.
    let mut misattested = *roster.page_for(SlotDomain::Entity, slot).unwrap();
    let relation_slot = fixture.relation.slot_index() as u64;
    misattested.content = roster
        .page_for(SlotDomain::Relation, relation_slot)
        .unwrap()
        .content;
    let refused = fixture
        .cold
        .read_slot(&source, &misattested, slot, &execution, 1 << 24);
    assert!(matches!(
        refused.unwrap_err(),
        RelationalResidencyDemandFailure::StorageUnavailable(failure) if failure.cause == Cause::IntegrityMismatch
    ));
}

#[test]
fn a_summary_whose_roster_differs_from_the_leaf_is_refused() {
    let fixture = region_with_history();
    let mut cold = fixture.cold.clone();
    let mut pages = (*cold.head_pages).clone();
    pages.pages.pop().expect("the fixture has head pages");
    cold.head_pages = Arc::new(pages);
    let cell = RelationalRegionResidency::cold(cold).unwrap();
    let failure = head_demand(&cell, 1 << 24).unwrap_err();
    assert_eq!(failure.cause, Cause::IntegrityMismatch);
    assert_eq!(cell.leases.load(Ordering::SeqCst), 0);
}

#[test]
fn each_head_page_alone_recomputes_its_roster_summary() {
    let fixture = region_with_history();
    let host = worth_harness::facade::execution_fixture::serial_request();
    let execution = worth_execution::ExecutionRequest::serial(&host);
    let symbols = fixture.cold.symbols.interner_snapshot();
    let catalog = crate::durability::checkpoints::aspect_state_images::CheckpointAspectContractCatalog::from_contracts(
        fixture.cold.schema.retained_aspect_contracts(),
    )
    .unwrap();
    worth_relational_branch::internal_port::branch::root::capture::with_reconstruction_fixture_for_test(|lane| {
        for reference in &fixture.cold.head_pages.pages {
            let page = worth_relational_storage::internal_port::storage::residency::head_page_members::decode_head_page(
                lane,
                &mut |_, _| Ok(()),
                &fixture.source.members[&reference.locator],
                reference,
                fixture.cold.partition_id,
                fixture.cold.schema_carrier_digest,
            )
            .unwrap();
            let partition = crate::durability::checkpoints::images::partition_from_image_for_request(
                lane,
                page.partition.clone(),
                fixture.cold.schema.aspect_plans(),
                &catalog,
                &execution,
            )
            .unwrap();
            let recomputed = PartitionContentCommitment::page_content_of(
                lane,
                &execution,
                &partition,
                page.domain,
                page.first_slot,
                &page.physical,
                &page.facts.frontiers,
                &symbols,
            )
            .unwrap();
            assert_eq!(recomputed, reference.content, "page {:?}@{}", page.domain, page.first_slot);
        }
    });
}
