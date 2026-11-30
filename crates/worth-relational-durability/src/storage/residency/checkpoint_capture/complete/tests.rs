//! Genuine published Struct/history source, prior whole wire and actual custody.
use super::*;
use contracts::durability::data::recovery_stop::RelationalRecoveryStop;
use contracts::identity::data::primitives::{KindId, PartitionId};
use contracts::identity::data::record_ids::EntityId;
use std::sync::Arc;
use worth_execution::ExecutionRequest;
use worth_execution::{CancellationSource, SerialMemoryBudget, SerialRequest};
use worth_foundational::facade::ContractValidationInput;
use worth_relational_contracts::internal_port as contracts;
use worth_relational_storage::internal_port::storage::data::checkpoint_member::RelationalCheckpointMember;
use worth_relational_storage::internal_port::storage::residency::region_image::{
    RegionHeadImage, RegionHistoryImage, RelationalRegionImage, RelationalRegionImageKind,
};
use worth_relational_storage::internal_port::storage::residency::region_publication::PreparedResidentRegion;
use worth_relational_storage::internal_port::storage::residency::region_schema::RelationalRegionSchema;
#[path = "tests/fixture.rs"]
pub mod fixture_data;
struct Fixture {
    prepared: PreparedResidentRegion,
    schema: Arc<dyn RelationalRegionSchema>,
    symbols: contracts::symbols::data::string_interner::StringInterner,
    schema_digest: [u8; 32],
}

fn fixture() -> Fixture {
    worth_relational_branch::internal_port::branch::root::capture::with_reconstruction_fixture_for_test(|fixture_lane| {
        let (partition, schema) = fixture_data::original_partition();
        let host = worth_harness::facade::execution_fixture::serial_request();
        let request = ExecutionRequest::serial(&host);
        let schema_digest = crate::durability::data::DurableBranchRootSchemaImage::capture(&schema)
            .unwrap()
            .carrier_digest();
        let symbols = contracts::symbols::data::string_interner::StringInterner::default();
        let prepared =
            PreparedResidentRegion::initial(fixture_lane, &request, partition, &symbols).unwrap();
        Fixture {
            prepared,
            schema,
            symbols,
            schema_digest,
        }
    })
}

fn captured(fixture: &Fixture, request: &ExecutionRequest<'_, '_>) -> CapturedCompleteRegion {
    fixture
        .prepared
        .retention
        .cell()
        .capture_complete_for_request(
            request,
            fixture.schema.as_ref(),
            fixture.schema_digest,
            &fixture.symbols,
        )
        .unwrap()
}
fn bytes(member: &RelationalCheckpointMember) -> &worth_execution::ExecutionImmutableBytes {
    match member {
        RelationalCheckpointMember::New { bytes, .. } => bytes,
        _ => panic!("Complete emits original Full bytes"),
    }
}
fn member(
    emitted: &CapturedCompleteRegion,
    locator: worth_relational_storage::internal_port::durability::medium::RelationalDurableMemberLocator,
) -> &worth_execution::ExecutionImmutableBytes {
    emitted
        .members
        .iter()
        .find(|member| member.locator() == locator)
        .map(bytes)
        .expect("leaf member is emitted")
}

/// The logical head: the emitted summary with every emitted page merged back.
fn merged_head(
    lane: &contracts::storage::substrate::maintenance::reconstruction::ReconstructionLane<'_>,
    emitted: &CapturedCompleteRegion,
    schema_digest: [u8; 32],
) -> RegionHeadImage {
    let leaf = &emitted.leaf;
    let frame = RelationalRegionImage::decode(
        lane,
        &mut |_, _| Ok(()),
        member(emitted, leaf.head),
        leaf.head,
        leaf.partition_id,
        schema_digest,
        RelationalRegionImageKind::Head,
    )
    .unwrap();
    let mut head: RegionHeadImage = rmp_serde::from_slice(frame.payload).unwrap();
    let pages = leaf.head_pages.pages.iter().map(|reference| {
        worth_relational_storage::internal_port::storage::residency::head_page_members::decode_head_page(
            lane,
            &mut |_, _| Ok(()),
            member(emitted, reference.locator),
            reference,
            leaf.partition_id,
            schema_digest,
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
}

#[test]
fn complete_full_current_wire_matches_prior_nontrivial_head_and_history_bytes() {
    worth_relational_branch::internal_port::branch::root::capture::with_reconstruction_fixture_for_test(|fixture_lane| {
        let fixture = fixture();
        let scope = worth_relational_storage::internal_port::storage::residency::OperationResidency::new();
        let region = fixture
            .prepared
            .retention
            .capture_region(&scope)
            .unwrap()
            .unwrap();
        let host = worth_harness::facade::execution_fixture::serial_request();
        let request = ExecutionRequest::serial(&host);
        let lane = fixture_lane;
        let old = crate::storage::residency::region_capture::capture_region_members(
            lane,
            &request,
            &region.partition,
            region.commitment.as_ref().unwrap(),
            fixture.schema.as_ref(),
            fixture.schema_digest,
        )
        .unwrap();
        let emitted = captured(&fixture, &request);
        assert_eq!(bytes(&emitted.members[0]).as_ref(), old.head.summary.1);
        assert_eq!(*emitted.leaf.head_pages, old.head.roster);
        for (locator, page) in &old.head.pages {
            assert_eq!(member(&emitted, *locator).as_ref(), page.as_slice());
        }
        assert_eq!(bytes(&emitted.members[1]).as_ref(), old.history.1);
        assert_eq!(emitted.leaf.head, old.head.summary.0);
        assert_eq!(emitted.leaf.history, old.history.0);
        assert_eq!(emitted.leaf.kind_authority, old.kind_authority);
        let head = merged_head(lane, &emitted, fixture.schema_digest);
        assert!(head.partition.entity_arena.extra.iter().any(|extra|extra.authoritative_aspect_state.as_ref().is_some_and(|state|
        state.entries().iter().any(|entry|matches!(entry.value(),ContractValidationInput::Struct(value) if value.fields().count()>1)))));
        let (_, frontiers) = head.history_frontiers.into_arenas();
        assert!(frontiers
            .iter()
            .any(|(_, frontier)| frontier.last.is_some() && !frontier.siblings.is_empty()));
        let frame = RelationalRegionImage::decode(
            lane,
            &mut |_, _| Ok(()),
            bytes(&emitted.members[1]),
            emitted.leaf.history,
            emitted.leaf.partition_id,
            fixture.schema_digest,
            RelationalRegionImageKind::History,
        )
        .unwrap();
        let history: RegionHistoryImage = rmp_serde::from_slice(frame.payload).unwrap();
        assert!(history.relations.iter().any(|row| row.earlier.len() > 1));
        assert!(
            history
                .reverse_adjacency_kinds
                .iter()
                .filter(|row| !row.kinds.is_empty())
                .count()
                > 1
        );
        assert!(history.relations.iter().all(|row| row.prefix.is_none()));
        assert_eq!(
            region
                .commitment
                .as_ref()
                .unwrap()
                .digest(region.partition.partition_id),
            emitted.leaf.content_digest
        );
    })
}
#[test]
fn complete_region_ack_busy_and_stop_preserve_original_binding_then_refund() {
    let fixture = fixture();
    let cell = fixture.prepared.retention.cell();
    let budget = SerialMemoryBudget::new(Some(64 * 1024 * 1024));
    let host = SerialRequest::from_memory(budget.clone(), CancellationSource::new().token(), None);
    let request = ExecutionRequest::serial(&host);
    let first = captured(&fixture, &request);
    let held = cell.checkpoint_bindings.lock().unwrap();
    assert!(matches!(
        first.publication.try_acknowledge_for_request(&request),
        Err(RegionCheckpointAcknowledgementDenial::Busy)
    ));
    assert!(held.is_empty());
    drop(held);
    let cancellation = CancellationSource::new();
    cancellation.cancel();
    let stopped = SerialRequest::from_memory(budget.clone(), cancellation.token(), None);
    assert!(matches!(
        first
            .publication
            .try_acknowledge_for_request(&ExecutionRequest::serial(&stopped)),
        Err(RegionCheckpointAcknowledgementDenial::Stopped(
            RelationalRecoveryStop::Request(_)
        ))
    ));
    assert!(cell.checkpoint_bindings.lock().unwrap().is_empty());
    drop(
        first
            .publication
            .try_acknowledge_for_request(&request)
            .unwrap(),
    );
    assert_eq!(
        cell.checkpoint_bindings
            .lock()
            .unwrap()
            .get(&fixture.schema_digest)
            .unwrap()
            .leaf,
        first.leaf
    );
    let next = captured(&fixture, &request);
    let displaced = next
        .publication
        .try_acknowledge_for_request(&request)
        .unwrap()
        .unwrap();
    assert_eq!(
        displaced
            ._original
            .get(&fixture.schema_digest)
            .unwrap()
            .leaf,
        first.leaf
    );
    drop(first);
    drop(next);
    drop(fixture);
    assert!(
        budget.charged_memory_bytes() > 0,
        "actual displaced original SDK owner still holds its grants"
    );
    drop(displaced);
    assert_eq!(budget.charged_memory_bytes(), 0);
}
#[test]
fn complete_region_emitted_byte_alias_retains_only_its_actual_grant() {
    let fixture = fixture();
    let denied_budget = SerialMemoryBudget::new(Some(0));
    let denied = SerialRequest::from_memory(
        denied_budget.clone(),
        CancellationSource::new().token(),
        None,
    );
    assert!(matches!(
        fixture
            .prepared
            .retention
            .cell()
            .capture_complete_for_request(
                &ExecutionRequest::serial(&denied),
                fixture.schema.as_ref(),
                fixture.schema_digest,
                &fixture.symbols
            ),
        Err(RelationalRecoveryStop::Request(_))
    ));
    assert_eq!(denied_budget.charged_memory_bytes(), 0);
    assert!(fixture
        .prepared
        .retention
        .cell()
        .checkpoint_bindings
        .lock()
        .unwrap()
        .is_empty());
    let budget = SerialMemoryBudget::new(Some(64 * 1024 * 1024));
    let host = SerialRequest::from_memory(budget.clone(), CancellationSource::new().token(), None);
    let emitted = captured(&fixture, &ExecutionRequest::serial(&host));
    let alias = bytes(&emitted.members[0]).clone();
    let payload_bill = alias.charged_payload_bytes().unwrap();
    assert!(payload_bill > 0);
    // The SDK owns its private byte-control layout. Independently construct one
    // real public byte owner; never duplicate that layout in Native's oracle.
    let reference_budget = SerialMemoryBudget::new(Some(64 * 1024 * 1024));
    let reference_host = SerialRequest::from_memory(
        reference_budget.clone(),
        CancellationSource::new().token(),
        None,
    );
    let mut reference = worth_execution::ExecutionRequestArrayBuilder::allocate(
        ExecutionRequest::serial(&reference_host),
        alias.len(),
    )
    .unwrap();
    reference.extend_from_slice(alias.bytes()).unwrap();
    let reference = reference.seal_immutable_bytes().unwrap();
    let bill = reference_budget.charged_memory_bytes();
    assert_eq!(reference.charged_payload_bytes(), Some(payload_bill));
    assert!(
        bill > payload_bill,
        "the actual independent SDK control is funded"
    );
    drop(reference);
    assert_eq!(reference_budget.charged_memory_bytes(), 0);
    assert!(budget.charged_memory_bytes() > bill);
    drop(emitted);
    drop(fixture);
    assert_eq!(budget.charged_memory_bytes(), bill);
    assert!(alias.starts_with(
        worth_relational_storage::internal_port::storage::residency::region_image::MAGIC
    ));
    drop(alias);
    assert_eq!(budget.charged_memory_bytes(), 0);
}
