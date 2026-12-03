use super::*;
use crate::config::data::{AdjacencyBackend, AdjacencyPolicy, ResidencyBudget};
use crate::durability::medium::RelationalDurableMemberLocator;
use crate::schema::data::{AspectContractPlanCatalog, RelationalSchemaRegistry};
use crate::storage::data::history_member_directory::RelationalHistoryMemberDirectory;
use crate::storage::data::record_directory_pages::{PagedRecordDirectory, PagedRecordMembership};
use crate::storage::overlay::{PartitionContentCommitment, PartitionState};
use crate::storage::residency::chunked::region_placement::RegionChunkPlacement;
use crate::storage::residency::cold_readmission::ColdRegionReadmission;
use crate::storage::residency::working_set::{ResidencyPoolKind, WorkingSetAccountant};
use crate::storage::residency::{
    LiveRecordCounts, RelationalRegionKindCommitment, RelationalRegionSchema,
};
use crate::storage::substrate::{EntityArena, RelationArena};

#[derive(Debug, Default)]
struct DummySchema(RelationalSchemaRegistry, AspectContractPlanCatalog);

impl RelationalRegionSchema for DummySchema {
    fn registry(&self) -> &RelationalSchemaRegistry {
        &self.0
    }
    fn aspect_plans(&self) -> &AspectContractPlanCatalog {
        &self.1
    }
    fn retained_aspect_contracts(&self) -> &[worth_foundational::facade::AspectContract] {
        &[]
    }
}

static DUMMY_READMISSION: ColdRegionReadmission = ColdRegionReadmission::new(
    |_, _, _, _| unreachable!(),
    |_, _, _, _, _| unreachable!(),
    |_, _, _, _, _, _| unreachable!(),
    |_, _, _, _, _, _| unreachable!(),
    |_, _, _| unreachable!(),
    crate::storage::residency::cold_readmission::SparseRegionCodec {
        read: |_, _, _, _, _, _| unreachable!(),
        publish: |_, _, _, _, _| unreachable!(),
    },
);

fn dummy_region(partition_id: PartitionId) -> Arc<ResidentRegion> {
    let partition = PartitionState {
        partition_id,
        adjacency_policy: AdjacencyPolicy {
            backend: AdjacencyBackend::InlineSmallDegreeAdjacency,
            small_degree_inline_capacity: 4,
        },
        relation_overlay_is_sparse: false,
        entity_arena: EntityArena::with_capacity(0),
        relation_arena: RelationArena::with_capacity(0),
        adjacency: Default::default(),
        reverse_adjacency: Default::default(),
    };
    Arc::new(ResidentRegion {
        symbol_requirements: OnceLock::new(),
        history_presence: crate::storage::residency::history_presence::HistoryPresence::complete(),
        partition,
        sealed_watermarks: crate::storage::substrate::SealedAllocationWatermarks::capture(),
        _history_custody: None,
        commitment: Some(PartitionContentCommitment::default()),
        _memory: None,
        kind_indexes: None,
        working_set: OnceLock::new(),
    })
}

fn bound_cold_cell(
    pid: PartitionId,
    schema: [u8; 32],
    digest: [u8; 32],
) -> Arc<RelationalRegionResidency> {
    let loc = RelationalDurableMemberLocator {
        sha256: [0x11; 32],
        length: 64,
    };
    let cold = RelationalColdRegion {
        readmission: &DUMMY_READMISSION,
        kind_authority: RelationalRegionKindCommitment {
            head: Default::default(),
            history: Default::default(),
        },
        source: None,
        partition_id: pid,
        head: loc,
        head_pages: Default::default(),
        history: loc,
        history_members: Arc::new(RelationalHistoryMemberDirectory::default()),
        schema: Arc::new(DummySchema::default()),
        schema_carrier_digest: schema,
        symbols: Default::default(),
        content_digest: digest,
        directory: Arc::new(PagedRecordDirectory {
            entities: PagedRecordMembership::empty(),
            relations: PagedRecordMembership::empty(),
            pages: Vec::new(),
        }),
        live_counts: LiveRecordCounts::default(),
        entity_slots: 0,
        relation_slots: 0,
        unavailable_records: 0,
        chunks: Arc::new(RegionChunkPlacement::empty()),
    };
    let cell = Arc::new(RelationalRegionResidency {
        partition_id: pid,
        checkpoint_bindings: std::sync::Mutex::new(Default::default()),
        backing: Some(cold),
        head_readmission: None,
        raw_head: std::sync::Mutex::new(None),
        raw_full: std::sync::Mutex::new(None),
        slot_cache: super::super::slot_cache::BoundedSlotCache::default(),
        state: std::sync::Mutex::new(super::super::RegionState::new(
            super::super::ResidencyState::Cold,
            None,
        )),
        damage: OnceLock::new(),
        symbol_inheritance: OnceLock::new(),
        symbol_aliases: OnceLock::new(),
        layered_symbols: OnceLock::new(),
        leases: std::sync::atomic::AtomicUsize::new(0),
        working_set: OnceLock::new(),
        _control_memory: None,
    });
    let budget = ResidencyBudget {
        head_working_set_bytes: 512 * 1024,
        historical_working_set_bytes: 512 * 1024,
        max_in_flight_fill_bytes: 256 * 1024,
        streaming_window_bytes: 16 * 1024,
    };
    cell.bind_working_set(&WorkingSetAccountant::new(budget), ResidencyPoolKind::Head)
        .unwrap();
    cell
}

#[test]
fn m2_basis_identity_validation_kills_stale_rewarm_mutant() {
    let (pid, schema) = (PartitionId(1), [0xAA; 32]);
    let v1_stale = dummy_region(pid);
    let obs_v1 = BasisIdentity::observed(pid, &v1_stale, schema, ResidencyLevelKind::Head).unwrap();
    let mut v2_digest = obs_v1.content_digest;
    v2_digest[0] ^= 0xFF;

    let cell_v1 = bound_cold_cell(pid, schema, obs_v1.content_digest);
    let mut adm_ok = cell_v1.admit_working_set(ResidencyDemand::Head);
    let ok = cell_v1
        .charge_loaded(
            dummy_region(pid),
            adm_ok.as_mut(),
            ResidencyLevelKind::Head,
            64,
        )
        .unwrap();
    assert_eq!(
        ok.commitment.as_ref().unwrap().digest(pid),
        obs_v1.content_digest
    );

    let cell_v2 = bound_cold_cell(pid, schema, v2_digest);
    let mut adm_stale = cell_v2.admit_working_set(ResidencyDemand::Head);
    let err = cell_v2
        .charge_loaded(
            v1_stale.clone(),
            adm_stale.as_mut(),
            ResidencyLevelKind::Head,
            64,
        )
        .unwrap_err();
    assert!(matches!(err, Failure::StorageUnavailable(u) if u.cause == Cause::IntegrityMismatch));

    set_m2_skip_basis_validation_for_test(true);
    let mut adm_mut = cell_v2.admit_working_set(ResidencyDemand::Head);
    let bad = cell_v2
        .charge_loaded(v1_stale, adm_mut.as_mut(), ResidencyLevelKind::Head, 64)
        .unwrap();
    set_m2_skip_basis_validation_for_test(false);
    assert_ne!(bad.commitment.as_ref().unwrap().digest(pid), v2_digest);
}
