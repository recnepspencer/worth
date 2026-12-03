//! Corruption targets the actual pinned storage image selected for an SDK read.
use super::RelationalRuntime;
use crate::{identity::data::EntityId, snapshots::data::SnapshotHandle};
use worth_foundational::facade::{AspectFieldLocator, AspectValue};

impl RelationalRuntime {
    #[doc(hidden)]
    pub fn corrupt_snapshot_field_for_test(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        snapshot: &SnapshotHandle,
        entity: EntityId,
        locator: &AspectFieldLocator,
        replacement: Option<AspectValue>,
    ) -> bool {
        if snapshot.runtime_instance_id() != self.runtime_instance_id() {
            return false;
        }
        let Some(binding) = self
            .visibility
            .handles
            .active_binding(snapshot.snapshot_id())
        else {
            return false;
        };
        let root = self.services.symbols.with_read(|symbols| {
            crate::storage::substrate::maintenance::ReconstructionLane::enter_reconstruction(
                |lane| {
                    binding.basis.root().corrupt_field_image_for_test(
                        lane,
                        execution,
                        entity,
                        locator,
                        replacement,
                        symbols,
                    )
                },
            )
        });
        let Some(root) = root else { return false };
        let basis = crate::history::retention::VisibilitySnapshotBasis::from_applied_root(
            (*binding.branch_id).clone(),
            binding.version_id,
            root,
        );
        // Retain the issued snapshot identity and its original closed read policy.
        self.visibility
            .handles
            .remove_active(snapshot.snapshot_id());
        self.visibility.handles.insert_active(
            snapshot.snapshot_id(),
            crate::runtime::state::subsystems::SnapshotHandleBinding::new(
                basis,
                binding.read_policy,
            ),
        );
        self.visibility.cache.clear();
        true
    }

    #[cfg(test)]
    pub(crate) fn rebuild_lineage_derived_indexes_for_test(&self) -> crate::runtime::LineageState {
        crate::storage::substrate::maintenance::ReconstructionLane::enter_reconstruction(|lane| {
            let mut snapshot = self.lineage.snapshot_for_reconstruction(lane);
            assert!(
                snapshot.rebuild_derived_indexes_if_full(lane),
                "full-history test runtime holds recovery token"
            );
            snapshot
        })
    }
}

#[cfg(test)]
impl crate::runtime::RelationalRuntime {
    pub(crate) fn set_retention_capacity_for_test(
        &mut self,
        max_live_root_obligations: usize,
        max_retired_branch_roots: usize,
    ) {
        self.unshared_state_mut()
            .expect("retention capacity test support requires the only handle to this runtime")
            .history
            .reset_retention_owner_with_test_limits_for_test(
                max_live_root_obligations,
                max_retired_branch_roots,
            );
    }

    pub(crate) fn fill_retired_branch_name_capacity_for_test(&self) {
        self.history.exhaust_retired_branch_name_roster_for_test();
    }
}

#[cfg(any(test, debug_assertions))]
impl RelationalRuntime {
    #[doc(hidden)]
    pub fn certification_paged_pending_reservation_count(&self) -> u64 {
        self.record_identity.paged_pending_reservation_count()
    }

    #[doc(hidden)]
    pub fn certification_pending_reservations(&self) -> Vec<(u8, u32, u64, u32, bool)> {
        self.record_identity.certification_pending_reservations()
    }

    #[doc(hidden)]
    pub fn certification_persisted_chk24_pending_reservations(
        &self,
    ) -> Vec<(u8, u32, u64, u32, bool)> {
        self.record_identity
            .certification_persisted_chk24_pending_reservations()
            .expect("read persisted CHK24 pending reservations")
    }

    /// Inert S9 rendezvous: synchronizes two threads inside `prepare_branch_transaction`.
    /// Compiled out of release builds (`cfg(any(test, debug_assertions))`) and sealed by Law 1.
    #[doc(hidden)]
    pub fn certification_arm_preparation_rendezvous_for_test(
        barrier: std::sync::Arc<std::sync::Barrier>,
    ) {
        crate::mvcc::transaction::RelationalPreparationPort::arm_preparation_rendezvous(barrier);
    }

    /// Certification-only M1 mutant toggle inside `worth-relational-storage` (compiled out of release builds).
    #[doc(hidden)]
    pub fn certification_set_m1_skip_raw_cache_clear_for_test(skip: bool) {
        crate::storage::residency::cell::eviction::set_m1_skip_raw_cache_clear_for_test(skip);
    }

    /// Certification-only M3 head-summary mutant toggle (compiled out of release builds).
    #[doc(hidden)]
    pub fn certification_set_m3_omit_head_kind_for_test(
        kind: Option<crate::identity::data::KindId>,
    ) {
        crate::storage::residency::chunked::sealing::set_m3_omit_head_kind_for_test(kind);
    }

    /// Certification-only M3 adjacency-summary mutant toggle (compiled out of release builds).
    #[doc(hidden)]
    pub fn certification_set_m3_omit_adjacency_kind_for_test(
        kind: Option<crate::identity::data::KindId>,
    ) {
        crate::storage::residency::chunked::sealing::set_m3_omit_adjacency_kind_for_test(kind);
    }

    /// Exercises oversized single-vertex hub adjacency directly on the hub entity's
    /// own Relational `REG8` adjacency continuation pages under `tight_pool_bytes`.
    /// Returns `(traversed_relations, continuation_pages, decoded_adjacency_bytes,
    /// peak_charged_bytes, continuation_evictions, cell_was_resident)`.
    #[doc(hidden)]
    pub fn certification_scan_hub_adjacency_continuation(
        &self,
        branch: &crate::history::data::BranchId,
        hub: EntityId,
        rel_kind: crate::identity::data::KindId,
        tight_pool_bytes: u64,
    ) -> (
        Vec<crate::identity::data::RelationId>,
        u64,
        u64,
        u64,
        u64,
        bool,
    ) {
        use crate::config::data::ResidencyBudget;
        use crate::storage::residency::chunked::canonical_read::{
            read_chunk_canonical, ChunkResidency, SlotSelection,
        };
        use crate::storage::residency::chunked::member_io::ChunkMemberSource;
        use crate::storage::residency::chunked::region_projection::seal_region_chunks;
        use crate::storage::residency::chunked::slot_projection::{
            AdjacencyEdge, CanonicalChunkVisitor, SlotVersion,
        };
        use crate::storage::residency::chunked::slot_range::SlotDomain;
        use crate::storage::residency::working_set::{ResidencyPoolKind, WorkingSetAccountant};
        use std::collections::BTreeMap;
        use std::sync::Arc;

        struct MapSource(
            BTreeMap<crate::durability::medium::RelationalDurableMemberLocator, Vec<u8>>,
        );
        impl ChunkMemberSource for MapSource {
            fn read_range(
                &self,
                member: crate::durability::medium::RelationalDurableMemberLocator,
                offset: u64,
                target: &mut [u8],
            ) -> Result<usize, crate::storage::data::RelationalStorageUnavailableCause>
            {
                let bytes = self.0.get(&member).ok_or(
                    crate::storage::data::RelationalStorageUnavailableCause::MissingMember,
                )?;
                let tail = &bytes[offset as usize..];
                let count = tail.len().min(target.len());
                target[..count].copy_from_slice(&tail[..count]);
                Ok(count)
            }
        }

        struct HubVisitor {
            accountant: Arc<WorkingSetAccountant>,
            rel_kind: crate::identity::data::KindId,
            relations: Vec<crate::identity::data::RelationId>,
            peak_charged: u64,
        }
        impl CanonicalChunkVisitor for HubVisitor {
            type Error = std::convert::Infallible;
            fn slot_begin(
                &mut self,
                _slot: u64,
                _head: Option<&SlotVersion>,
            ) -> Result<(), Self::Error> {
                Ok(())
            }
            fn history_version(&mut self, _version: &SlotVersion) -> Result<(), Self::Error> {
                Ok(())
            }
            fn adjacency_edge(&mut self, edge: &AdjacencyEdge) -> Result<(), Self::Error> {
                if edge.relation_kind == self.rel_kind {
                    self.relations.push(edge.relation);
                }
                let charged = self.accountant.charged_bytes(ResidencyPoolKind::Head);
                self.peak_charged = self.peak_charged.max(charged);
                Ok(())
            }
            fn slot_end(&mut self) -> Result<(), Self::Error> {
                Ok(())
            }
        }

        let root = self
            .history
            .branch_cell(branch)
            .and_then(|cell| cell.root())
            .expect("branch root exists");
        let region = root
            .checkpoint_regions()
            .into_iter()
            .find(|r| r.partition_id == hub.partition_id)
            .expect("hub partition exists");
        let cell_was_resident = region.cell.working_set_observation().resident;
        let tight = WorkingSetAccountant::new(ResidencyBudget {
            head_working_set_bytes: tight_pool_bytes,
            historical_working_set_bytes: tight_pool_bytes,
            max_in_flight_fill_bytes: tight_pool_bytes.max(64 * 1024),
            streaming_window_bytes: 4096,
        });
        let residency = ChunkResidency::new(&tight, ResidencyPoolKind::Head);
        let hub_slot = hub.slot_index() as u64;
        let mut visitor = HubVisitor {
            accountant: Arc::clone(&tight),
            rel_kind,
            relations: Vec::new(),
            peak_charged: 0,
        };

        let continuation_pages = if let Ok(recorded) = region.cell.recorded_chunks() {
            let chunk = recorded
                .directory()
                .domain_chunks(SlotDomain::Entity)
                .find(|c| c.semantic().slot_range().contains(hub_slot))
                .expect("hub chunk in cold directory");
            let pages = chunk
                .binding()
                .continuation_directory_locator()
                .map_or(0, |d| d.entry_count);
            read_chunk_canonical(
                &residency,
                recorded.source(),
                SlotDomain::Entity,
                chunk.binding(),
                SlotSelection::One(hub_slot),
                &mut visitor,
            )
            .expect("bounded cold hub adjacency traversal");
            pages
        } else {
            let read = root.read();
            let crate::storage::residency::PartitionProbe::Resident(partition) =
                read.peek_full_region_with_symbols(hub.partition_id, &self.services.symbols)
            else {
                panic!("memory hub partition must be resident when unbacked");
            };
            let sealed = seal_region_chunks(partition, &mut |_, _| Ok::<(), ()>(()))
                .expect("seal memory hub region chunks");
            let directory = sealed
                .placement
                .admit()
                .expect("admit memory hub placement");
            let source = MapSource(sealed.members.into_iter().collect());
            let chunk = directory
                .domain_chunks(SlotDomain::Entity)
                .find(|c| c.semantic().slot_range().contains(hub_slot))
                .expect("hub chunk in memory directory");
            let pages = chunk
                .binding()
                .continuation_directory_locator()
                .map_or(0, |d| d.entry_count);
            read_chunk_canonical(
                &residency,
                &source,
                SlotDomain::Entity,
                chunk.binding(),
                SlotSelection::One(hub_slot),
                &mut visitor,
            )
            .expect("bounded memory hub adjacency traversal");
            pages
        };

        let decoded_bytes =
            (visitor.relations.len() as u64) * (std::mem::size_of::<AdjacencyEdge>() as u64);
        let evictions = residency.continuation_observation().evictions;
        (
            visitor.relations,
            continuation_pages,
            decoded_bytes,
            visitor.peak_charged,
            evictions,
            cell_was_resident,
        )
    }

    /// Cold-vs-canonical adjacency summary verification on a real checkpointed cold cell.
    /// Returns `(summary_hits, canonical_hits, forged_omitted_edge_caught)`.
    #[doc(hidden)]
    pub fn certification_verify_cold_adjacency_summary(
        &self,
        branch: &crate::history::data::BranchId,
        partition: crate::identity::data::PartitionId,
        rel_kind: crate::identity::data::KindId,
    ) -> (usize, usize, bool) {
        use crate::storage::residency::chunked::consolidation::{
            verify_bound_chunk, ChunkVerificationRefusal,
        };
        use crate::storage::residency::chunked::region_reader::RecordedChunkScan;
        use crate::storage::residency::chunked::semantic_entry::ChunkSemanticEntry;
        use crate::storage::residency::chunked::slot_range::SlotDomain;
        use crate::storage::residency::chunked::summary_scan::ScanPruning;

        let root = self
            .history
            .branch_cell(branch)
            .and_then(|cell| cell.root())
            .expect("branch root exists");
        let region = root
            .checkpoint_regions()
            .into_iter()
            .find(|r| r.partition_id == partition)
            .expect("partition exists");
        let recorded = region.cell.recorded_chunks().expect("cold recorded chunks");
        let pruned = recorded
            .scan(
                RecordedChunkScan::Adjacency(rel_kind),
                ScanPruning::Summaries,
            )
            .expect("summary-pruned cold adjacency scan");
        let canonical = recorded
            .scan(
                RecordedChunkScan::Adjacency(rel_kind),
                ScanPruning::Canonical,
            )
            .expect("canonical cold adjacency scan");
        assert_eq!(pruned.hits, canonical.hits);

        let chunk = recorded
            .directory()
            .domain_chunks(SlotDomain::Entity)
            .next()
            .expect("entity chunk exists");
        verify_bound_chunk(
            recorded.residency(),
            recorded.source(),
            chunk.semantic(),
            chunk.binding(),
        )
        .expect("unmutated sealed chunk passes cold verification");

        // Forge an omitted-edge summary on the real persisted chunk entry -> cold verifier catches it!
        let mut val = serde_json::to_value(chunk.semantic()).expect("serialize semantic entry");
        val["head_summary"]["adjacency_kinds"] = serde_json::json!([]);
        let forged: ChunkSemanticEntry = serde_json::from_value(val).expect("deserialize forged");
        assert!(!forged.head_summary().may_contain_adjacency(rel_kind));
        let caught = matches!(
            verify_bound_chunk(
                recorded.residency(),
                recorded.source(),
                &forged,
                chunk.binding()
            ),
            Err(ChunkVerificationRefusal::CommitmentDiverged { .. })
        );
        (pruned.hits.len(), canonical.hits.len(), caught)
    }
}
