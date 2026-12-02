//! Automatic changed-history retirement rides in the next plain mutation's
//! WAL member instead of paying a member of its own.
//!
//! After a head move, the retirement of the interiors it left unprotected is
//! deferred once: those commits stay ordinary, readable history. The next
//! plain mutation begins that retirement before its canonical commit and
//! stages the `HistoryRetired` record into the same member; its commits are
//! fenced in the catalog's retiring set only while that mutation runs, and
//! leave live history once the member's real receipt arrives, before the
//! mutation returns. A second deferral without a plain mutation in between
//! retires at once through the ordinary publication. A record that never
//! becomes durable loses nothing; its commits stay installed (capacity only).
use crate::durability::{
    Submitted, WorldArtifactInput, WorldDurableArtifact, WorldDurableMediumBinding,
    WorldDurablePublicationStop as Stop, WorldDurableSettlementStop as Settlement,
};
use crate::history::PendingDurableHistoryRetirement;
use crate::identity::CompositeCommitIdentity;
use crate::lifecycle::owner::RuntimeWorldOwnerRoot;
use std::sync::Arc;

/// One staged `HistoryRetired` record and the retirement it settles.
pub(in crate::lifecycle) struct StagedHistoryRetirement {
    pending: PendingDurableHistoryRetirement,
    subject: WorldDurableArtifact,
    commits: usize,
}

impl std::fmt::Debug for StagedHistoryRetirement {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StagedHistoryRetirement")
            .field("commits", &self.commits)
            .finish_non_exhaustive()
    }
}

impl<D, I, E, Ctx, T> RuntimeWorldOwnerRoot<D, I, E, Ctx, T>
where
    D: Copy + Ord + std::fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    /// `true` defers a changed-history retirement to the next plain mutation;
    /// `false` when one is already deferred, so this one retires now.
    pub(in crate::lifecycle) fn defer_changed_retirement(&self) -> bool {
        use std::sync::atomic::Ordering;
        if self.state.retirement_due.swap(true, Ordering::AcqRel) {
            self.state.retirement_due.store(false, Ordering::Release);
            return false;
        }
        true
    }

    /// Commits retired inside plain mutations since the last report.
    pub(in crate::lifecycle) fn take_unreported_retirements(&self) -> Vec<CompositeCommitIdentity> {
        std::mem::take(&mut *self.unreported_retirements())
    }

    fn unreported_retirements(&self) -> std::sync::MutexGuard<'_, Vec<CompositeCommitIdentity>> {
        self.state
            .unreported_retirements
            .lock()
            .unwrap_or_else(|e| e.into_inner())
    }

    /// Inside a plain mutation, before its canonical commit: begins the
    /// deferred retirement and stages its record into that commit's member.
    pub(in crate::lifecycle) fn stage_deferred_retirement(
        &self,
        binding: &Arc<WorldDurableMediumBinding>,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) {
        use std::sync::atomic::Ordering;
        if !self.state.retirement_due.swap(false, Ordering::AcqRel) {
            return;
        }
        let pending = self
            .state
            .history
            .begin_durable_retire_changed_history(true);
        let retired = match self.stage_history_retirement(binding, pending, execution) {
            Ok(retired) => retired,
            Err(pending) => self
                .drive_durable_history_retirement_with_chunk_size(
                    binding,
                    pending,
                    super::HISTORY_RETIRED_CHUNK_SIZE,
                    execution,
                )
                .map(|(retired, _)| retired)
                .unwrap_or_default(),
        };
        self.unreported_retirements().extend(retired);
    }

    /// A plain mutation refused before any effect withdraws the record it
    /// staged; the retirement stays deferred and its commits stay readable.
    pub(in crate::lifecycle) fn withdraw_staged_retirement(&self) {
        let Some(binding) = &self.state.durable else {
            return;
        };
        let mut slot = self
            .state
            .staged_retirement
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let Some(staged) = slot.take() else {
            return;
        };
        if binding.withdraw_staged(&staged.subject) {
            staged.pending.release_remaining_proven_no_effect();
            self.state
                .retirement_due
                .store(true, std::sync::atomic::Ordering::Release);
        } else {
            *slot = Some(staged);
        }
    }

    /// After that mutation's member: takes the staged record's receipt and
    /// retires its commits from live history.
    pub(in crate::lifecycle) fn settle_deferred_retirement(
        &self,
        binding: &Arc<WorldDurableMediumBinding>,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) {
        let retired = self.settle_staged_history_retirement(binding, execution);
        self.unreported_retirements().extend(retired);
    }

    /// Stages a retirement that fits one record, answering the commits it
    /// already retired (none while staged). `Err` returns it untouched for
    /// the ordinary publication.
    pub(in crate::lifecycle) fn stage_history_retirement(
        &self,
        binding: &Arc<WorldDurableMediumBinding>,
        pending: PendingDurableHistoryRetirement,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<Vec<CompositeCommitIdentity>, PendingDurableHistoryRetirement> {
        let commits = pending.remaining().len();
        if commits == 0 || commits > super::HISTORY_RETIRED_CHUNK_SIZE {
            return Err(pending);
        }
        let mut slot = self
            .state
            .staged_retirement
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if slot.is_some() {
            return Err(pending);
        }
        let owner = binding.binding().owner();
        let durable: Vec<_> = pending
            .remaining()
            .iter()
            .map(|commit| {
                worth_foundational::facade::DurableCompositeCommitIdentity::from_recorded(
                    owner,
                    commit.ordinal(),
                )
            })
            .collect();
        let Ok(subject) = WorldDurableArtifact::from_input(
            WorldArtifactInput::HistoryRetired {
                owner,
                commits: &durable,
                retiring_incarnation: binding.binding().incarnation(),
            },
            execution,
        ) else {
            return Err(pending);
        };
        match binding.stage(&subject, execution) {
            Ok(Submitted::Staged) => {
                *slot = Some(StagedHistoryRetirement {
                    pending,
                    subject,
                    commits,
                });
                Ok(Vec::new())
            }
            Ok(Submitted::Committed(_)) => {
                drop(slot);
                Ok(self.retire_settled(pending, commits))
            }
            // The medium published it on its own and it is in flight: the
            // same subject settles, never a second frame of the same commits.
            Err(Stop::Pending) => {
                drop(slot);
                Ok(
                    match binding.publish_until_settled(&subject, execution, None) {
                        Ok(_) => self.retire_settled(pending, commits),
                        Err(Settlement::Publication(Stop::Refused(_))) => {
                            pending.release_remaining_proven_no_effect();
                            Vec::new()
                        }
                        Err(_) => {
                            pending.fence_indeterminate_and_release_suffix(commits);
                            Vec::new()
                        }
                    },
                )
            }
            // Direct fallback publication ended indeterminate or requires
            // recovery evidence: the record may already be durable in the WAL,
            // so its commits must stay fenced instead of returning to the
            // ordinary path where a later cancellation/error could release them.
            Err(Stop::Unresolved | Stop::EvidenceRequired) => {
                drop(slot);
                pending.fence_indeterminate_and_release_suffix(commits);
                Ok(Vec::new())
            }
            // Subject was never submitted: ordinary retirement handles it.
            Err(Stop::Refused(_) | Stop::BlockedByPriorBarrier { .. } | Stop::Busy) => Err(pending),
        }
    }

    fn retire_settled(
        &self,
        mut pending: PendingDurableHistoryRetirement,
        commits: usize,
    ) -> Vec<CompositeCommitIdentity> {
        let entries = pending.commit_next(commits);
        let retired = self.reclaim_retired_entries(entries);
        let _ = pending.finish_all();
        retired
    }

    /// Settles the staged retirement from its real receipt, publishing what
    /// is staged if it must. Answers the commits it retired.
    pub(in crate::lifecycle) fn settle_staged_history_retirement(
        &self,
        binding: &Arc<WorldDurableMediumBinding>,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Vec<CompositeCommitIdentity> {
        let mut slot = self
            .state
            .staged_retirement
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let Some(staged) = slot.take() else {
            return Vec::new();
        };
        let StagedHistoryRetirement {
            pending,
            subject,
            commits,
        } = staged;
        match binding.publish_until_settled(&subject, execution, None) {
            Ok(_) => {
                drop(slot);
                self.retire_settled(pending, commits)
            }
            Err(Settlement::Publication(Stop::Refused(_))) => {
                pending.release_remaining_proven_no_effect();
                Vec::new()
            }
            // Still staged or contended: keep it for the next settlement.
            Err(Settlement::PendingRequest(_) | Settlement::Publication(Stop::Busy)) => {
                *slot = Some(StagedHistoryRetirement {
                    pending,
                    subject,
                    commits,
                });
                Vec::new()
            }
            Err(Settlement::Publication(_)) => {
                pending.fence_indeterminate_and_release_suffix(commits);
                Vec::new()
            }
        }
    }
}
