//! Durable history retirement publication and pin reclamation helpers.
use crate::history::{HistoryReclamationDenial, PendingDurableHistoryRetirement};
use crate::identity::CompositeCommitIdentity;
use crate::lifecycle::owner::RuntimeWorldOwnerRoot;
#[path = "history_reclamation/staged.rs"]
mod staged;
pub(in crate::lifecycle) use staged::DeferredRetirementState;

/// Keep each `HistoryRetired` frame well under the 64 KiB artifact ceiling.
const HISTORY_RETIRED_CHUNK_SIZE: usize = 1000;

pub(in crate::lifecycle) enum HistoryRetirementSelection<'a> {
    /// Changed, unprotected interiors. `deferrable` is the automatic
    /// retirement after a plain mutation, which may ride in the next one's
    /// WAL member; an explicit request retires at once and may trim undo depth.
    Changed {
        deferrable: bool,
    },
    UnprotectedBehind(&'a CompositeCommitIdentity),
    RetiredBranch(&'a CompositeCommitIdentity),
}

impl<D, I, E, Ctx, T> RuntimeWorldOwnerRoot<D, I, E, Ctx, T>
where
    D: Copy + Ord + std::fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    pub(in crate::lifecycle) fn reclaim_history(
        &self,
        selection: HistoryRetirementSelection<'_>,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<crate::history::RetiredBranchHistoryRelease, HistoryReclamationDenial> {
        use HistoryRetirementSelection as Selection;
        let _operation = self
            .reserve_recovery_operation_if_open_and_bootstrapped()
            .map_err(|_| {
                HistoryReclamationDenial::OwnerUnavailable(
                    crate::lifecycle::RuntimeWorldOwnerUnavailable::new(),
                )
            })?;
        execution
            .consult()
            .map_err(HistoryReclamationDenial::Request)?;
        let history = &self.state.history;
        let (reclaimed, held) = if let Some(binding) = &self.state.durable {
            // A retirement staged earlier settles first, in retirement order,
            // with what the last plain mutation already retired.
            let mut settled = self.take_unreported_retirements();
            settled.extend(self.settle_staged_history_retirement(binding, execution));
            if matches!(selection, Selection::Changed { deferrable: true })
                && self.defer_changed_retirement()
            {
                // The next plain mutation retires these commits in its own WAL
                // member; until then they stay ordinary readable history.
                return Ok(crate::history::RetiredBranchHistoryRelease::new(
                    settled, None,
                ));
            }
            let pending = match selection {
                Selection::Changed { deferrable } => {
                    Ok(history.begin_durable_retire_changed_history(deferrable))
                }
                Selection::UnprotectedBehind(keep) => {
                    history.begin_durable_retire_unprotected_history(keep)
                }
                Selection::RetiredBranch(from) => {
                    history.begin_durable_release_retired_branch_history(from)
                }
            }
            .map_err(HistoryReclamationDenial::Catalog)?;
            let (reclaimed, held) = self.drive_durable_history_retirement_with_chunk_size(
                binding,
                pending,
                HISTORY_RETIRED_CHUNK_SIZE,
                execution,
            )?;
            settled.extend(reclaimed);
            (settled, held)
        } else {
            let (retired, held) = match selection {
                Selection::Changed { deferrable } => {
                    Ok((history.retire_changed_history(deferrable), None))
                }
                Selection::UnprotectedBehind(keep) => history
                    .retire_unprotected_history(keep)
                    .map(|entries| (entries, None)),
                Selection::RetiredBranch(from) => history.release_retired_branch_history(from),
            }
            .map_err(HistoryReclamationDenial::Catalog)?;
            (self.reclaim_retired_entries(retired), held)
        };
        Ok(crate::history::RetiredBranchHistoryRelease::new(
            reclaimed, held,
        ))
    }

    pub(in crate::lifecycle) fn drive_durable_history_retirement_with_chunk_size(
        &self,
        binding: &std::sync::Arc<crate::durability::WorldDurableMediumBinding>,
        mut pending: PendingDurableHistoryRetirement,
        chunk_size: usize,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<
        (
            Vec<CompositeCommitIdentity>,
            Option<CompositeCommitIdentity>,
        ),
        HistoryReclamationDenial,
    > {
        use crate::durability::{
            WorldArtifactInput, WorldDurableArtifact, WorldDurablePublicationStop as Stop,
            WorldDurableSettlementStop as Settlement,
        };
        use worth_foundational::facade::DurableCompositeCommitIdentity;
        let chunk_size = chunk_size.max(1);
        if pending.remaining().is_empty() {
            let held = pending.finish_all();
            return Ok((Vec::new(), held));
        }
        let owner = binding.binding().owner();
        let retiring_incarnation = binding.binding().incarnation();
        let mut reclaimed = Vec::with_capacity(pending.remaining().len());
        while !pending.remaining().is_empty() {
            if let Err(stop) = execution.consult() {
                let resume_from = pending.next_resume_commit();
                pending.release_remaining_proven_no_effect();
                return Err(frame_failure_denial(
                    reclaimed,
                    resume_from,
                    false,
                    Some(stop),
                ));
            }
            let chunk_len = pending.remaining().len().min(chunk_size);
            let durable_commits: Vec<DurableCompositeCommitIdentity> = pending.remaining()
                [..chunk_len]
                .iter()
                .map(|commit| {
                    DurableCompositeCommitIdentity::from_recorded(owner, commit.ordinal())
                })
                .collect();
            let frame = WorldDurableArtifact::from_input(
                WorldArtifactInput::HistoryRetired {
                    owner,
                    commits: &durable_commits,
                    retiring_incarnation,
                },
                execution,
            );
            let (indeterminate, request_stop) = match frame {
                Ok(subject) => match binding.publish_until_settled(&subject, execution, None) {
                    Ok(_) => {
                        let entries = pending.commit_next(chunk_len);
                        reclaimed.extend(self.reclaim_retired_entries(entries));
                        continue;
                    }
                    Err(Settlement::PendingRequest(stop)) => (true, Some(stop)),
                    Err(Settlement::Publication(Stop::Refused(refusal))) => {
                        (false, request_stop(refusal.into_cause()))
                    }
                    Err(Settlement::Publication(
                        Stop::Busy | Stop::BlockedByPriorBarrier { .. },
                    )) => (false, None),
                    Err(Settlement::Publication(_)) => (true, None),
                },
                Err(denial) => (false, request_stop(denial)),
            };
            let resume_from = pending.next_resume_commit();
            if indeterminate {
                pending.fence_indeterminate_and_release_suffix(chunk_len);
            } else {
                pending.release_remaining_proven_no_effect();
            }
            return Err(frame_failure_denial(
                reclaimed,
                resume_from,
                indeterminate,
                request_stop,
            ));
        }
        let held = pending.finish_all();
        Ok((reclaimed, held))
    }

    /// Drops removed history entries, releases any durable checkpoint origins
    /// for those commits, and releases the pins they held.
    pub(super) fn reclaim_retired_entries(
        &self,
        retired: crate::history::RetiredHistoryEntries,
    ) -> Vec<crate::identity::CompositeCommitIdentity> {
        let identities: Vec<_> = retired
            .iter()
            .filter_map(|slot| slot.get())
            .map(|entry| entry.commit().identity().clone())
            .collect();
        let commit_results: Vec<_> = retired
            .iter()
            .filter_map(|slot| slot.get())
            .filter_map(|entry| entry.live_relational_commit_result())
            .collect();
        let ordinals: std::collections::BTreeSet<u64> = identities
            .iter()
            .map(|identity| identity.ordinal())
            .collect();
        drop(retired);
        if let Some(relational) = &self.state.relational {
            let basis_port = relational.basis_port();
            for result in &commit_results {
                let _ = basis_port.release_commit_result_snapshot(result);
            }
        }
        drop(commit_results);
        if let Some(binding) = &self.state.durable {
            binding.dispose_checkpoint_commits(&ordinals);
        }
        identities
    }
}

fn frame_failure_denial(
    reclaimed: Vec<CompositeCommitIdentity>,
    resume_from: Option<CompositeCommitIdentity>,
    indeterminate: bool,
    request_stop: Option<worth_execution::ExecutionStop>,
) -> HistoryReclamationDenial {
    if reclaimed.is_empty() && (!indeterminate || request_stop.is_none()) {
        if let Some(stop) = request_stop {
            return HistoryReclamationDenial::Request(stop);
        }
        HistoryReclamationDenial::OwnerUnavailable(
            crate::lifecycle::RuntimeWorldOwnerUnavailable::new(),
        )
    } else {
        HistoryReclamationDenial::PartialPublication {
            reclaimed,
            resume_from,
            indeterminate,
            request_stop,
        }
    }
}

fn request_stop(
    denial: crate::durability::WorldDurableMediumDenial,
) -> Option<worth_execution::ExecutionStop> {
    match denial {
        crate::durability::WorldDurableMediumDenial::Request(stop) => Some(stop),
        _ => None,
    }
}
