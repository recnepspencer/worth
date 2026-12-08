//! Producer-written region members and their immutable counted archive.
use worth_relational_contracts::internal_port as contracts;
use worth_relational_storage::internal_port::durability::medium::member_custody::{
    RelationalDurableMemberCustody, RelationalDurableMemberCustodyOwnerPort as _,
};
use worth_relational_storage::internal_port::storage::residency::cell::{
    RelationalColdRegion, RelationalRegionResidency,
};
#[path = "region_fixture/placement_registration.rs"]
pub mod placement_registration;
pub(super) use super::checkpoint_inputs::CountedSource;
use contracts::publication::patch::data::patch_position::PatchStreamPosition;
use contracts::storage::data::storage_unavailable::RelationalStorageUnavailableCause as Cause;
use placement_registration::{ControlledCustodyOwner, CustodyOwner};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use worth_execution::{ExecutionImmutableBytes, ExecutionRequest};
use worth_relational_storage::internal_port::durability::medium::cold_source::{
    RelationalDurableColdSource, RelationalDurableMemberLocator,
};
use worth_relational_storage::internal_port::durability::medium::member_custody::retirement::{
    RelationalDurableMemberRetirementObservation, RelationalDurableMemberRetirementRefusal,
};
use worth_relational_storage::internal_port::durability::medium::read_protection::refusal::RelationalDurableOwnedReadRefusal;

use crate::durability::native_region_fixture;

pub(super) struct RegionFixture {
    pub(super) cell: Arc<RelationalRegionResidency>,
    pub(super) cold: RelationalColdRegion,
    pub(super) source: Arc<CountedSource>,
    pub(super) entity: contracts::identity::data::record_ids::EntityId,
    pub(super) relation: contracts::identity::data::record_ids::RelationId,
    pub(super) expected_digest: [u8; 32],
    pub(super) expected_history: usize,
    pub(super) partition:
        worth_relational_storage::internal_port::storage::overlay::partition::PartitionState,
}

pub(super) fn region_with_history() -> RegionFixture {
    worth_relational_branch::internal_port::branch::root::capture::with_reconstruction_fixture_for_test(|fixture_lane| {
        let native_region_fixture::HistoryPartition {
            partition,
            entity,
            relation,
            schema,
            symbols,
        } = native_region_fixture::populated_partition();
        let host = worth_harness::facade::execution_fixture::serial_request();
        let execution = &ExecutionRequest::serial(&host);
        let lane = fixture_lane;
        let expected_history = partition
            .entity_arena
            .metadata_history_at(entity.slot_index())
            .unwrap()
            .len();
        assert!(
            expected_history > 1,
            "fixture must have real committed history"
        );
        let (commitment, _) = worth_relational_storage::internal_port::storage::overlay::partition_content::PartitionContentCommitment::capture(
            lane, execution, &partition, &symbols,
        )
        .unwrap();
        let expected_digest = commitment.digest(partition.partition_id);
        let schema_digest = crate::durability::data::DurableBranchRootSchemaImage::capture(&schema)
            .unwrap()
            .carrier_digest();
        let codec = &crate::storage::residency::region_load::CHECKPOINT_REGION_READMISSION;
        let members = (codec.capture_members)(
            lane,
            execution,
            &partition,
            &commitment,
            schema.as_ref(),
            schema_digest,
        )
        .unwrap();
        let directory = members.directory.seal(lane, execution).unwrap();
        let source = Arc::new(CountedSource {
            history: members.history.0,
            members: [members.head.summary.clone(), members.history.clone()]
                .into_iter()
                .chain(members.head.pages.iter().cloned())
                .chain(members.chunks.members.iter().cloned())
                .chain(directory.members.iter().cloned())
                .collect::<BTreeMap<_, _>>(),
            reads: AtomicUsize::new(0),
            history_reads: AtomicUsize::new(0),
            corrupt: AtomicBool::new(false),
        });
        let symbol_authority =
            worth_relational_storage::internal_port::runtime::state::subsystems::services::symbol_table::RuntimeSymbolTable::default(
            );
        symbol_authority.replace(symbols);
        let cold = RelationalColdRegion {
            readmission: codec,
            directory: directory.descriptor,
            history_members: members.history_members,
            kind_authority: members.kind_authority,
            source: Some(source.clone()),
            partition_id: partition.partition_id,
            head: members.head.summary.0,
            head_pages: Arc::new(members.head.roster.clone()),
            history: members.history.0,
            schema,
            schema_carrier_digest: schema_digest,
            symbols: symbol_authority,
            content_digest: expected_digest,
            live_counts: super::LiveRecordCounts::from_partition(&partition),
            entity_slots: partition.entity_arena.slot_count(),
            relation_slots: partition.relation_arena.slot_count(),
            unavailable_records: partition.entity_arena.lifecycle_counts().unavailable
                + partition.relation_arena.lifecycle_counts().unavailable,
            chunks: Arc::new(members.chunks.placement.clone()),
        };
        RegionFixture {
            cell: RelationalRegionResidency::cold(cold.clone()).unwrap(),
            cold,
            source,
            entity,
            relation,
            expected_digest,
            expected_history,
            partition,
        }
    })
}

#[derive(Debug)]
pub(super) struct CustodySource {
    pub(super) source: Arc<CountedSource>,
    pub(super) active: Arc<AtomicUsize>,
    pub(super) refusal: Mutex<Option<Cause>>,
}

impl RelationalDurableColdSource for CustodySource {
    fn read_member_owned(
        &self,
        request: &ExecutionRequest<'_, '_>,
        original: &(dyn std::any::Any + Send + Sync),
        locator: RelationalDurableMemberLocator,
        limit: u64,
    ) -> Result<ExecutionImmutableBytes, RelationalDurableOwnedReadRefusal> {
        use worth_relational_storage::internal_port::durability::medium::read_protection::refusal::RelationalDurableOwnedReadRefusal as Refusal;
        request
            .check_live()
            .map_err(|cause| Refusal::Request(cause.into()))?;
        let owner = original
            .downcast_ref::<ControlledCustodyOwner>()
            .ok_or(Refusal::ForeignProtection)?;
        if !owner.registered
            || !Arc::ptr_eq(&owner.active, &self.active)
            || owner.source_issuer.as_ptr() != Arc::as_ptr(&self.source)
        {
            return Err(Refusal::ForeignProtection);
        }
        // The provider validates its actual original registration, then reads its immutable archive.
        // No manufactured child token or alternate issuer participates.
        self.source.funded_member(request, locator, limit)
    }
    fn retain_members_for_request(
        &self,
        request: &ExecutionRequest<'_, '_>,
        members: &[RelationalDurableMemberLocator],
        issuer: std::sync::Weak<dyn RelationalDurableColdSource>,
    ) -> Result<RelationalDurableMemberCustody, RelationalDurableOwnedReadRefusal> {
        use worth_relational_storage::internal_port::durability::medium::read_protection::refusal::RelationalDurableOwnedReadRefusal as Refusal;
        RelationalDurableMemberCustody::try_new_from_source_for_request(issuer, request, || {
            if let Some(cause) = *self.refusal.lock().unwrap() {
                return Err(Refusal::Storage(cause));
            }
            let source: Arc<dyn RelationalDurableColdSource> = self.source.clone();
            let child = RelationalDurableMemberCustody::capture(&source, request, members)?;
            // There is no fallible step after this actual registration.
            self.active.fetch_add(1, Ordering::SeqCst);
            Ok(ControlledCustodyOwner {
                source_issuer: Arc::downgrade(&self.source),
                active: self.active.clone(),
                registered: true,
                child: child.into_retirement(),
            })
        })
    }

    fn validate_member_custody_retirement(
        &self,
        original: &(dyn std::any::Any + Send + Sync),
    ) -> Result<(), RelationalDurableMemberRetirementRefusal> {
        use worth_relational_storage::internal_port::durability::medium::member_custody::retirement::RelationalDurableMemberRetirementRefusal as Refusal;
        let owner = original
            .downcast_ref::<ControlledCustodyOwner>()
            .ok_or(Refusal::ForeignCustody)?;
        if !Arc::ptr_eq(&owner.active, &self.active)
            || owner.source_issuer.as_ptr() != Arc::as_ptr(&self.source)
        {
            return Err(Refusal::ForeignCustody);
        }
        Ok(())
    }

    fn advance_member_custody_retirement(
        &self,
        request: &ExecutionRequest<'_, '_>,
        original: &mut (dyn std::any::Any + Send + Sync),
    ) -> RelationalDurableMemberRetirementObservation {
        use worth_relational_storage::internal_port::durability::medium::member_custody::retirement::RelationalDurableMemberRetirementObservation as Observation;
        if let Err(cause) = self.validate_member_custody_retirement(original) {
            return Observation::Refused(cause);
        }
        let owner = original
            .downcast_mut::<ControlledCustodyOwner>()
            .expect("validated original registration");
        // self.source is an immutable strong anchor throughout this callback.
        let observation = owner.child.advance(request, self.source.as_ref());
        if matches!(observation, Observation::Complete) && owner.registered {
            owner.active.fetch_sub(1, Ordering::SeqCst);
            owner.registered = false;
        }
        observation
    }

    fn retain_members(
        &self,
        members: &[RelationalDurableMemberLocator],
    ) -> Result<RelationalDurableMemberCustody, Cause> {
        if let Some(cause) = *self.refusal.lock().unwrap() {
            return Err(cause);
        }
        let source = self.source.retain_members(members)?;
        self.active.fetch_add(1, Ordering::SeqCst);
        Ok(RelationalDurableMemberCustody::new(CustodyOwner {
            active: self.active.clone(),
            _source: source,
        }))
    }

    fn read_member(
        &self,
        locator: RelationalDurableMemberLocator,
        limit: u64,
    ) -> Result<Vec<u8>, Cause> {
        self.source.read_member(locator, limit)
    }

    fn read_commit(&self, position: PatchStreamPosition, limit: u64) -> Result<Vec<u8>, Cause> {
        self.source.read_commit(position, limit)
    }
}

pub(super) fn with_memory_request<R>(
    memory: worth_execution::SerialMemoryBudget,
    observe: impl FnOnce(ExecutionRequest<'_, '_>) -> R,
) -> R {
    let host = worth_harness::facade::execution_fixture::serial_request_with_memory(memory);
    observe(ExecutionRequest::serial(&host))
}

use crate::durability::data::{CapturedCheckpointMembers, RelationalCheckpointManifest};
use worth_relational_branch::internal_port::indexes::data::DerivedIndexArtifacts;
use worth_relational_storage::internal_port::storage::data::checkpoint_member::RelationalCheckpointMember;
use worth_relational_storage::internal_port::storage::data::member_frame;
use worth_relational_storage::internal_port::storage::data::member_frame::MemberKind;
use worth_relational_storage::internal_port::storage::residency::region_publication::PreparedResidentRegion;

#[derive(Debug)]
pub(super) struct SelectedRegionArchive {
    pub(crate) manifest: RelationalCheckpointManifest,
    pub(crate) members: CapturedCheckpointMembers,
}

pub(super) fn selected_region_archive(
    partition: &worth_relational_storage::internal_port::storage::overlay::partition::PartitionState,
    schema: &dyn worth_relational_storage::internal_port::storage::residency::region_schema::RelationalRegionSchema,
    schema_digest: [u8; 32],
    symbols: &contracts::symbols::data::string_interner::StringInterner,
    request: &ExecutionRequest<'_, '_>,
) -> SelectedRegionArchive {
    worth_relational_branch::internal_port::branch::root::capture::with_reconstruction_fixture_for_test(|fixture_lane| {
        let prepared =
            PreparedResidentRegion::initial(fixture_lane, request, partition.clone(), symbols)
                .unwrap();
        let captured = capture_complete_region(
            prepared.retention.cell(), request, schema, schema_digest, symbols,
        ).unwrap();
        let (derived_indexes, indexes) = member_frame::encode(
            MemberKind::DerivedIndex,
            &(DerivedIndexArtifacts::default(), Option::<()>::None, 0_u16),
        )
        .unwrap();
        let mut members = Vec::from(captured.members);
        members.push(RelationalCheckpointMember::New {
            locator: derived_indexes,
            bytes: ExecutionImmutableBytes::from_external_bytes(Arc::new(
                indexes.into_boxed_slice(),
            )),
        });
        let manifest = crate::durability::data::selected_region_archive::selected_region_manifest(
            captured.leaf,
            schema_digest,
            derived_indexes,
        );
        manifest.assert_original_flat_wire();
        SelectedRegionArchive {
            manifest,
            members: CapturedCheckpointMembers::capture(request, members.len(), members).unwrap(),
        }
    })
}

impl RegionFixture {
    /// Members one whole Head readmission reads: the summary and every page.
    pub(super) fn head_member_reads(&self) -> usize {
        1 + self.cold.head_pages.pages.len()
    }
}

use crate::durability::data::RelationalNativeCheckpointCaptureDenial as CaptureDenial;
use worth_relational_storage::internal_port::storage::data::checkpoint_region::RelationalCheckpointRegion;
use worth_relational_storage::internal_port::storage::residency::{
    checkpoint_capture::complete::CompleteRegionMemberSink,
    checkpoint_capture::RelationalCheckpointRegionPublication, chunked::member_io::ChunkMemberSink,
    region_schema::RelationalRegionSchema,
};

pub(in crate::internal_port::storage::residency) struct CapturedCompleteRegion {
    pub leaf: RelationalCheckpointRegion,
    pub publication: RelationalCheckpointRegionPublication,
    pub members: Vec<RelationalCheckpointMember>,
}

pub(in crate::internal_port::storage::residency) fn capture_complete_region(
    cell: &Arc<RelationalRegionResidency>,
    request: &ExecutionRequest<'_, '_>,
    schema: &dyn RelationalRegionSchema,
    schema_digest: [u8; 32],
    symbols: &contracts::symbols::data::string_interner::StringInterner,
) -> Result<CapturedCompleteRegion, CaptureDenial> {
    let mut sink = CapturedMembers(Vec::new());
    let capture =
        cell.capture_complete_for_request(request, schema, schema_digest, symbols, &mut sink)?;
    Ok(CapturedCompleteRegion {
        leaf: capture.leaf,
        publication: capture.publication,
        members: sink.0,
    })
}

struct CapturedMembers(Vec<RelationalCheckpointMember>);

impl ChunkMemberSink for CapturedMembers {
    fn put(
        &mut self,
        locator: RelationalDurableMemberLocator,
        bytes: Vec<u8>,
    ) -> Result<(), Cause> {
        let bytes =
            ExecutionImmutableBytes::from_external_bytes(Arc::new(bytes.into_boxed_slice()));
        self.0
            .push(RelationalCheckpointMember::New { locator, bytes });
        Ok(())
    }
}

impl CompleteRegionMemberSink for CapturedMembers {
    fn emit(
        &mut self,
        locator: RelationalDurableMemberLocator,
        bytes: ExecutionImmutableBytes,
    ) -> Result<(), CaptureDenial> {
        self.0
            .push(RelationalCheckpointMember::New { locator, bytes });
        Ok(())
    }
}
