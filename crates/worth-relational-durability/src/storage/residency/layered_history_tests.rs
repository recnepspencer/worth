//! Real encoded members cross Head capture, placement, reopen and Full demand.
use worth_relational_branch::internal_port::branch::root::capture::reconstruction_fixture::PartitionContentOracle as _;
use worth_relational_storage::internal_port::storage::substrate::record_arena::arena::slot_lifecycle::metadata::RecordArenaFixturePort as _;
use super::*;
use worth_relational_contracts::internal_port::identity::data::primitives::VersionId;
use worth_relational_storage::internal_port::storage::data::checkpoint_member::RelationalCheckpointMember;
use worth_relational_storage::internal_port::storage::data::history_member_directory::RelationalHistoryMemberDirectory;
use worth_relational_storage::internal_port::storage::overlay::partition::PartitionState;
use std::collections::BTreeSet;

#[test]
fn head_capture_acknowledges_and_carries_the_entire_layer_closure_without_loading() {
    worth_relational_branch::internal_port::branch::root::capture::with_reconstruction_fixture_for_test(|fixture_lane| {
        let request = worth_harness::facade::execution_fixture::serial_request();
        let execution = &worth_execution::ExecutionRequest::serial(&request);
        let fixture = region_with_history();
        let mut cold = fixture.cold.clone();
        let mut source = fixture.source.clone();
        let mut cell = fixture.cell.clone();
        let expected = fixture.expected_digest;
        for layer in 1..=4 {
            head_demand(&cell, 1 << 24).unwrap();
            let destination = source
                .members
                .keys()
                .copied()
                .filter(|member| *member != cold.head)
                .collect::<BTreeSet<_>>();
            let before = source.reads.load(Ordering::SeqCst);
            let captured = cell
                .capture_checkpoint(
                    execution,
                    cold.schema.as_ref(),
                    cold.schema_carrier_digest,
                    &cold.symbols.interner_snapshot(),
                    cold.readmission.capture_members,
                    Some(&destination),
                )
                .unwrap();
            assert_eq!(source.reads.load(Ordering::SeqCst), before);
            assert_eq!(captured.leaf.content_digest, expected);
            assert!(captured.members.iter().any(|member| matches!(member, RelationalCheckpointMember::Carried { locator } if *locator == cold.history)));
            let members = place(&captured.members, &source.members);
            // Ordinary fixture disposal happens after try_acknowledge released its guard.
            drop(captured.publication.try_acknowledge().unwrap());
            let current = members.keys().copied().collect::<BTreeSet<_>>();
            let repeated = cell
                .capture_checkpoint(
                    execution,
                    cold.schema.as_ref(),
                    cold.schema_carrier_digest,
                    &cold.symbols.interner_snapshot(),
                    cold.readmission.capture_members,
                    Some(&current),
                )
                .unwrap();
            assert!(repeated
                .members
                .iter()
                .all(|member| matches!(member, RelationalCheckpointMember::Carried { .. })));
            assert_eq!(repeated.history_dependencies, captured.history_dependencies);
            assert_eq!(source.reads.load(Ordering::SeqCst), before);
            let directory = RelationalHistoryMemberDirectory::readmit(
                fixture_lane,
                &captured.history_dependencies,
                [captured.leaf.history],
            )
            .unwrap();
            let next_source = counted(members, captured.leaf.history);
            cold = RelationalColdRegion {
                head: captured.leaf.head,
                head_pages: captured.leaf.head_pages.clone(),
                history: captured.leaf.history,
                history_members: Arc::new(directory),
                source: Some(next_source.clone()),
                kind_authority: captured.leaf.kind_authority,
                ..cold
            };
            cell = RelationalRegionResidency::cold(cold.clone()).unwrap();
            head_demand(&cell, 1 << 24).unwrap();
            assert_eq!(next_source.history_reads.load(Ordering::SeqCst), 0);
            let full = full_demand(&cell, 1 << 24).unwrap();
            assert_eq!(
                full.full_view()
                    .partition()
                    .partition_content_digest_for_test(&cold.symbols.interner_snapshot())
                    .unwrap(),
                expected
            );
            assert!(
                next_source.reads.load(Ordering::SeqCst) <= layer + 4,
                "shared bases are read within layer headroom"
            );
            source = next_source;
            // Start the next capture from a fresh Head cell, without the Full oracle.
            cell = RelationalRegionResidency::cold(cold.clone()).unwrap();
        }
    })
}

#[test]
fn appending_at_head_across_reopened_layers_matches_complete_history() {
    let fixture = region_with_history();
    let request = worth_harness::facade::execution_fixture::serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&request);
    let original = fixture
        .cold
        .read_head(fixture.cold.source.as_ref().unwrap(), execution, 1 << 24)
        .unwrap();
    let mut oracle = fixture
        .cold
        .read_full(
            fixture.cold.source.as_ref().unwrap(),
            &original,
            execution,
            1 << 24,
        )
        .unwrap()
        .partition
        .clone();
    let mut cold = fixture.cold.clone();
    let mut source = fixture.source.clone();
    for version in 1_000..1_004 {
        let head = cold
            .read_head(cold.source.as_ref().unwrap(), execution, 1 << 24)
            .unwrap();
        let mut partial = head.partition.clone();
        let extra = partial
            .entity_arena
            .get_slot(fixture.entity.slot_index())
            .unwrap()
            .extra()
            .clone();
        partial
            .entity_arena
            .apply_extra_update_for_test(
                fixture.entity.slot_index(),
                extra.clone(),
                VersionId(version),
            )
            .expect("fixture slot is materialized");
        oracle
            .entity_arena
            .apply_extra_update_for_test(fixture.entity.slot_index(), extra, VersionId(version))
            .expect("fixture slot is materialized");
        let before = source.reads.load(Ordering::SeqCst);
        let (next, next_source) = encode_layer(&cold, &source, &partial);
        assert_eq!(source.reads.load(Ordering::SeqCst), before);
        let reopened = RelationalRegionResidency::cold(next.clone()).unwrap();
        let full = full_demand(&reopened, 1 << 24).unwrap();
        let symbols = cold.symbols.interner_snapshot();
        assert_eq!(
            full.full_view()
                .partition()
                .partition_content_digest_for_test(&symbols)
                .unwrap(),
            oracle.partition_content_digest_for_test(&symbols).unwrap()
        );
        cold = next;
        source = next_source;
    }
}

#[test]
fn ancestor_damage_is_sticky_and_aggregate_input_limits_are_retryable() {
    let fixture = region_with_history();
    let request = worth_harness::facade::execution_fixture::serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&request);
    let head = fixture
        .cold
        .read_head(fixture.cold.source.as_ref().unwrap(), execution, 1 << 24)
        .unwrap();
    let (cold, source) = encode_layer(&fixture.cold, &fixture.source, &head.partition);
    let cell = RelationalRegionResidency::cold(cold.clone()).unwrap();
    head_demand(&cell, 1 << 24).unwrap();
    let limit = cold.history.length.max(fixture.cold.history.length);
    let failure = full_demand(&cell, limit).unwrap_err();
    assert!(matches!(failure.cause, Cause::LimitExceeded { .. }));
    head_demand(&cell, 1 << 24).unwrap();
    full_demand(&cell, 1 << 24).unwrap();

    let mut members = source.members.clone();
    members.get_mut(&fixture.cold.history).unwrap()[0] ^= 1;
    let damaged = counted(members, cold.history);
    let cell = RelationalRegionResidency::cold(RelationalColdRegion {
        source: Some(damaged.clone()),
        ..cold
    })
    .unwrap();
    head_demand(&cell, 1 << 24).unwrap();
    let failure = full_demand(&cell, 1 << 24).unwrap_err();
    assert_eq!(failure.cause, Cause::IntegrityMismatch);
    assert_eq!(
        failure.subject,
        RelationalStorageSubject::Region(fixture.entity.partition_id)
    );
    let before = damaged.reads.load(Ordering::SeqCst);
    assert_eq!(head_demand(&cell, 1 << 24).unwrap_err(), failure);
    assert_eq!(full_demand(&cell, 1 << 24).unwrap_err(), failure);
    assert_eq!(damaged.reads.load(Ordering::SeqCst), before);
}

pub(super) fn encode_layer(
    cold: &RelationalColdRegion,
    source: &Arc<CountedSource>,
    partition: &PartitionState,
) -> (RelationalColdRegion, Arc<CountedSource>) {
    worth_relational_branch::internal_port::branch::root::capture::with_reconstruction_fixture_for_test(|fixture_lane| {
        let request = worth_harness::facade::execution_fixture::serial_request();
        let execution = &worth_execution::ExecutionRequest::serial(&request);
        let symbols = cold.symbols.interner_snapshot();
        let (commitment, _) = PartitionContentCommitment::capture_layered(
            fixture_lane,
            &worth_execution::ExecutionRequest::serial(
                &worth_harness::facade::execution_fixture::serial_request(),
            ),
            partition,
            &symbols,
        )
        .unwrap();
        let captured = (cold.readmission.capture_members)(
            fixture_lane,
            execution,
            partition,
            &commitment,
            cold.schema.as_ref(),
            cold.schema_carrier_digest,
        )
        .unwrap();
        let mut members = BTreeMap::new();
        for member in captured.history_members.members(captured.history.0) {
            if member != captured.history.0 {
                members.insert(member, source.members[&member].clone());
            }
        }
        members.insert(captured.head.summary.0, captured.head.summary.1);
        members.extend(captured.head.pages);
        members.insert(captured.history.0, captured.history.1);
        members.extend(captured.chunks.members);
        let directory = captured.directory.seal(fixture_lane, execution).unwrap();
        members.extend(directory.members);
        let source = counted(members, captured.history.0);
        (
            RelationalColdRegion {
                directory: directory.descriptor,
                chunks: Arc::new(captured.chunks.placement),
                head: captured.head.summary.0,
                head_pages: Arc::new(captured.head.roster),
                history: captured.history.0,
                history_members: captured.history_members,
                content_digest: commitment.digest(partition.partition_id),
                kind_authority: captured.kind_authority,
                source: Some(source.clone()),
                ..cold.clone()
            },
            source,
        )
    })
}

pub(super) fn place(
    members: &[RelationalCheckpointMember],
    prior: &BTreeMap<RelationalDurableMemberLocator, Vec<u8>>,
) -> BTreeMap<RelationalDurableMemberLocator, Vec<u8>> {
    members
        .iter()
        .map(|member| match member {
            RelationalCheckpointMember::New { locator, bytes } => (*locator, bytes.to_vec()),
            RelationalCheckpointMember::Carried { locator } => (*locator, prior[locator].clone()),
            RelationalCheckpointMember::Placed { .. } => {
                unreachable!("these captures retain their isolated members")
            }
        })
        .collect()
}

pub(super) fn counted(
    members: BTreeMap<RelationalDurableMemberLocator, Vec<u8>>,
    history: RelationalDurableMemberLocator,
) -> Arc<CountedSource> {
    Arc::new(CountedSource {
        members,
        history,
        reads: AtomicUsize::new(0),
        history_reads: AtomicUsize::new(0),
        corrupt: AtomicBool::new(false),
    })
}

/// An overlay recipe whose rebuild fails, as over a damaged durable base.
#[derive(Debug)]
struct FailingRecipe;

impl crate::storage::residency::region_load::layered::source::DerivedMember for FailingRecipe {
    fn materialize(
        &self,
        _: &Arc<dyn RelationalDurableColdSource>,
        _: RelationalDurableMemberLocator,
    ) -> Result<Vec<u8>, Cause> {
        Err(Cause::Damaged)
    }
    fn resident_bytes(&self) -> u64 {
        0
    }
    fn bases(&self) -> Vec<RelationalDurableMemberLocator> {
        Vec::new()
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

#[test]
fn capture_refuses_an_overlay_member_whose_rebuild_fails_instead_of_carrying_it() {
    use crate::storage::residency::region_load::layered::source::{
        LayeredColdSource, OverlayMember,
    };
    let request = worth_harness::facade::execution_fixture::serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&request);
    let fixture = region_with_history();
    let mut cold = fixture.cold.clone();
    let overlay = BTreeMap::from([(
        cold.history,
        OverlayMember::Derived(Arc::new(FailingRecipe)),
    )]);
    cold.source = Some(LayeredColdSource::new(fixture.source.clone(), overlay));
    let cell = RelationalRegionResidency::cold(cold.clone()).unwrap();
    let captured = cell.capture_checkpoint(
        execution,
        cold.schema.as_ref(),
        cold.schema_carrier_digest,
        &cold.symbols.interner_snapshot(),
        cold.readmission.capture_members,
        None,
    );
    assert!(matches!(
        captured,
        Err(RelationalResidencyDemandFailure::StorageUnavailable(failure))
            if failure.cause == Cause::Damaged
    ));
}
