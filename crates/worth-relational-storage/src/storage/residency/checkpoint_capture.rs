use crate::durability::data::recovery_stop::RelationalRecoveryStop;
use complete::CapturedCompleteRegion;
use worth_execution::ExecutionRequest;
pub mod complete;
pub use complete::{RegionCheckpointAcknowledgementDenial, RetiredRegionCheckpointBindings};
use std::sync::Arc;

use super::RelationalRegionResidency;
use crate::storage::data::checkpoint_member::RelationalCheckpointMember;
use crate::storage::data::checkpoint_region::RelationalCheckpointRegion;
use crate::storage::data::history_member_directory::{
    RelationalCheckpointHistoryDependency, RelationalHistoryMemberDirectory,
};
use crate::storage::data::{
    RelationalStorageSubject, RelationalStorageUnavailable,
    RelationalStorageUnavailableCause as Cause,
};
use crate::storage::overlay::PartitionContentCommitment;
use crate::storage::residency::RelationalRegionSchema;
use crate::symbols::data::StringInterner;

#[derive(Debug, Clone)]
pub struct RecordedRegionCheckpoint {
    pub leaf: RelationalCheckpointRegion,
    pub(super) history_members: Arc<RelationalHistoryMemberDirectory>,
}

#[derive(Debug, Clone)]
pub struct RelationalCheckpointRegionPublication {
    cell: super::cell::RegionCellWeak,
    schema_digest: [u8; 32],
    recorded: RecordedRegionCheckpoint,
}

impl RelationalCheckpointRegionPublication {
    #[allow(
        clippy::result_unit_err,
        reason = "The checkpoint selection owner maps either refusal to Busy"
    )]
    pub fn try_acknowledge(&self) -> Result<Option<RecordedRegionCheckpoint>, ()> {
        let Some(cell) = self.cell.upgrade() else {
            return Ok(None);
        };
        let mut bindings = match cell.checkpoint_bindings.try_lock() {
            Ok(guard) => guard,
            Err(std::sync::TryLockError::Poisoned(error)) => error.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => return Err(()),
        };
        let displaced = bindings.get(&self.schema_digest).cloned();
        let mut candidate = bindings.clone();
        candidate
            .insert_cloned_native_in(
                &self.schema_digest,
                &self.recorded,
                worth_execution::ExecutionAllocationPolicy::SystemAllocation,
            )
            .map_err(|_| ())?;
        let old = std::mem::replace(&mut *bindings, candidate);
        drop(bindings);
        drop(old);
        Ok(displaced)
    }
}

pub struct RelationalCapturedRegionCheckpoint {
    pub leaf: RelationalCheckpointRegion,
    pub members: Vec<RelationalCheckpointMember>,
    pub publication: RelationalCheckpointRegionPublication,
    pub history_dependencies: Vec<RelationalCheckpointHistoryDependency>,
}

impl RelationalRegionResidency {
    /// Ordinary capture is load-free. A threshold crossing explicitly demands
    /// Full before writing a consolidated image, bounding restart-induced folds.
    pub fn capture_checkpoint(
        self: &Arc<Self>,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        schema: &dyn RelationalRegionSchema,
        schema_digest: [u8; 32],
        symbols: &StringInterner,
        capture_members: super::region_capture_data::RegionMemberCapture,
        current_members: Option<
            &std::collections::BTreeSet<crate::durability::medium::RelationalDurableMemberLocator>,
        >,
    ) -> Result<RelationalCapturedRegionCheckpoint, super::RelationalResidencyDemandFailure> {
        self.check_damage()?;
        let capture_members = self
            .history_codec()
            .map_or(capture_members, |codec| codec.capture_members);
        let binding = self
            .checkpoint_bindings
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(&schema_digest)
            .filter(|recorded| {
                current_members.is_none_or(|members| {
                    let held = |member: &_| {
                        members.contains(member) || self.overlay_member(*member).is_some()
                    };
                    recorded.leaf.leaf_members().all(|member| held(&member))
                        && recorded
                            .history_members
                            .members(recorded.leaf.history)
                            .iter()
                            .all(held)
                })
            })
            .cloned();
        let mut full = None;
        let binding = if binding.as_ref().is_some_and(|recorded| {
            super::history_capture_bound::needs_consolidation(
                &recorded.history_members,
                recorded.leaf.history,
            )
        }) {
            full = Some(self.demand_full(
                execution,
                super::history_capture_bound::FULL_HISTORY_READ_LIMIT,
                None,
            )?);
            None
        } else {
            binding
        };
        let (recorded, members) = if let Some(recorded) = binding {
            let mut required = recorded.history_members.members(recorded.leaf.history);
            required.extend(recorded.leaf.leaf_members());
            // A layered region's in-memory members are new; the rest carry.
            let members = required
                .into_iter()
                .map(|locator| {
                    match current_members
                        .is_none_or(|members| !members.contains(&locator))
                        .then(|| self.overlay_member(locator))
                        .flatten()
                    {
                        Some(bytes) => RelationalCheckpointMember::New {
                            locator,
                            bytes: worth_execution::ExecutionImmutableBytes::from_external_bytes(
                                bytes,
                            ),
                        },
                        None => RelationalCheckpointMember::Carried { locator },
                    }
                })
                .collect();
            (recorded, members)
        } else {
            let (lease, commitment, captured, directory) = loop {
                let lease = self
                    .lease_checkpoint_contents()?
                    .ok_or_else(|| self.capture_failure(Cause::SourceUnavailable))?;
                let partition = lease.checkpoint_contents();
                let content_symbols = if full.is_some() {
                    self.content_symbols(symbols)
                } else {
                    symbols.clone()
                };
                let (commitment, captured, directory) = crate::storage::substrate::maintenance::ReconstructionLane::enter_reconstruction(|lane| {
                    let (commitment, _) = PartitionContentCommitment::capture_layered(lane, execution, partition, &content_symbols)
                        .map_err(|error| super::content_capture::restore_failure_with_cause(partition.partition_id, error, Cause::IntegrityMismatch))?;
                    let captured = capture_members(lane, execution, partition, &commitment, schema, schema_digest)?;
                    let directory = captured.directory.seal(lane, execution).map_err(|error| error.into_failure(partition.partition_id))?;
                    Ok::<_,super::RelationalResidencyDemandFailure>((commitment,captured,directory))
                })?;
                if full.is_none()
                    && super::history_capture_bound::needs_consolidation(
                        &captured.history_members,
                        captured.history.0,
                    )
                {
                    full = Some(self.demand_full(
                        execution,
                        super::history_capture_bound::FULL_HISTORY_READ_LIMIT,
                        None,
                    )?);
                    continue;
                }
                break (lease, commitment, captured, directory);
            };
            let partition = lease.checkpoint_contents();
            let leaf = RelationalCheckpointRegion {
                kind_authority: captured.kind_authority,
                partition_id: partition.partition_id,
                content_digest: commitment.digest(partition.partition_id),
                directory: directory.descriptor,
                live_counts: super::LiveRecordCounts::from_partition(partition),
                entity_slots: partition.entity_arena.slot_count(),
                relation_slots: partition.relation_arena.slot_count(),
                unavailable_records: partition.entity_arena.lifecycle_counts().unavailable
                    + partition.relation_arena.lifecycle_counts().unavailable,
                head: captured.head.summary.0,
                head_pages: Arc::new(captured.head.roster),
                history: captured.history.0,
                chunks: Arc::new(captured.chunks.placement),
            };
            let required = captured.history_members.members(captured.history.0);
            let mut members = Vec::new();
            for locator in required
                .into_iter()
                .filter(|locator| *locator != captured.history.0)
            {
                if current_members.is_some_and(|members| !members.contains(&locator)) {
                    return Err(self.capture_failure(Cause::SourceUnavailable).into());
                }
                members.push(RelationalCheckpointMember::Carried { locator });
            }
            members.extend(complete::chunk_members(captured.chunks.members));
            members.extend(complete::chunk_members(directory.members));
            members.extend(complete::chunk_members(captured.head.pages));
            members.extend([captured.head.summary, captured.history].into_iter().map(
                |(locator, bytes)| RelationalCheckpointMember::New {
                    locator,
                    bytes: worth_execution::ExecutionImmutableBytes::from_external_bytes(
                        std::sync::Arc::new(bytes.into_boxed_slice()),
                    ),
                },
            ));
            (
                RecordedRegionCheckpoint {
                    leaf,
                    history_members: captured.history_members,
                },
                members,
            )
        };
        let required = recorded.history_members.members(recorded.leaf.history);
        let history_dependencies = recorded.history_members.declarations_for(&required);
        Ok(RelationalCapturedRegionCheckpoint {
            publication: RelationalCheckpointRegionPublication {
                cell: Self::downgrade(self),
                schema_digest,
                recorded: recorded.clone(),
            },
            leaf: recorded.leaf,
            members,
            history_dependencies,
        })
    }

    fn capture_failure(&self, cause: Cause) -> RelationalStorageUnavailable {
        RelationalStorageUnavailable {
            subject: RelationalStorageSubject::Region(self.partition_id),
            cause,
        }
    }
}

/// Verify the complete directory at checkpoint export; never return the capability.
pub fn verify_checkpoint_directory(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    directory: &super::RegionRecordDirectory,
    expected: &crate::storage::data::record_directory_pages::PagedRecordDirectory,
) -> Result<bool, super::RelationalResidencyDemandFailure> {
    crate::storage::substrate::maintenance::ReconstructionLane::enter_reconstruction(|lane| {
        directory
            .descriptor(lane, execution)
            .map(|actual| actual.as_ref() == expected)
            .map_err(|error| error.into_failure(directory.partition_id()))
    })
}

impl RelationalRegionResidency {
    pub fn capture_complete_for_request(
        self: &Arc<Self>,
        request: &ExecutionRequest<'_, '_>,
        schema: &dyn RelationalRegionSchema,
        schema_digest: [u8; 32],
        symbols: &dyn crate::symbols::data::SymbolTextLookup,
    ) -> Result<CapturedCompleteRegion, RelationalRecoveryStop> {
        request
            .consult()
            .map_err(|cause| RelationalRecoveryStop::Request(cause.into()))?;
        let lease = match self.lease_resident_full()? {
            Some(lease) => lease,
            None => self.demand_full(
                request,
                super::history_capture_bound::FULL_HISTORY_READ_LIMIT,
                None,
            )?,
        };
        lease.capture_checkpoint_data_for_request(request, schema, schema_digest, symbols)
    }
}

/// DATA projection consumes the actual same-cell counted Full observation.
impl super::RelationalResidencyLease<super::Full> {
    pub fn capture_checkpoint_data_for_request(
        &self,
        request: &ExecutionRequest<'_, '_>,
        schema: &dyn RelationalRegionSchema,
        schema_digest: [u8; 32],
        symbols: &dyn crate::symbols::data::SymbolTextLookup,
    ) -> Result<CapturedCompleteRegion, RelationalRecoveryStop> {
        crate::storage::substrate::maintenance::ReconstructionLane::enter_reconstruction(|lane| {
            self.cell().capture_full_contents_for_request(
                lane,
                self,
                request,
                schema,
                schema_digest,
                symbols,
            )
        })
    }
}
