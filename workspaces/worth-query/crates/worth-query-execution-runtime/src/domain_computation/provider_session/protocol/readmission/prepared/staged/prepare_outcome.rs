use super::super::super::super::{
    WorthQueryClosedProviderSessionDisposition, WorthQueryProviderSessionAffinity,
    WorthQueryProviderSessionDenialKind, WorthQueryProviderSessionFailure,
    WorthQueryProviderSessionProtocolCounters, WorthQueryProviderSessionProtocolStage,
    WorthQueryProviderSessionRecoveryPosture, WorthQuerySessionCommitOutcome,
};
use super::WorthQuerySessionBoundReadsAndEffects;

/// Staged session after the provider has accepted commit preparation.
pub struct WorthQuerySessionPrepareOutcome<'run> {
    affinity: WorthQueryProviderSessionAffinity<'run>,
    counters: WorthQueryProviderSessionProtocolCounters,
}

impl std::fmt::Debug for WorthQuerySessionPrepareOutcome<'_> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("WorthQuerySessionPrepareOutcome")
            .field("plan_identity", &self.affinity.plan().identity())
            .field("token_identity", &self.affinity.binding().token_identity())
            .finish_non_exhaustive()
    }
}

impl<'run> WorthQuerySessionBoundReadsAndEffects<'run> {
    pub(crate) fn prepare_for_commit(
        mut self,
    ) -> Result<WorthQuerySessionPrepareOutcome<'run>, WorthQueryProviderSessionFailure> {
        self.counters.called_provider();
        let invocation = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            self.affinity.session().provider().prepare_staged_session(
                &self
                    .affinity
                    .session()
                    .token()
                    .view(self.affinity.session().request()),
            )
        }));
        let failure = match invocation {
            Ok(Ok(())) => {
                return Ok(WorthQuerySessionPrepareOutcome {
                    affinity: self.affinity,
                    counters: self.counters,
                });
            }
            Ok(Err(failure)) => failure.at_stage(
                WorthQueryProviderSessionProtocolStage::StagedPreparation,
                self.counters,
            ),
            Err(_) => WorthQueryProviderSessionFailure::new(
                WorthQueryProviderSessionDenialKind::ProviderPanicked,
                WorthQueryProviderSessionProtocolStage::StagedPreparation,
                "provider panicked while preparing staged session work",
                self.counters,
            ),
        };
        self.counters.called_provider();
        let posture = self.affinity.session_mut().abort_after_failure();
        Err(failure.with_recovery_posture(posture))
    }
}

impl WorthQuerySessionPrepareOutcome<'_> {
    pub fn terminal_binding(
        &self,
    ) -> super::super::super::super::WorthQueryProviderSessionTerminalBinding {
        self.affinity.terminal_binding()
    }

    pub fn plan_identity(&self) -> &str {
        self.affinity.plan().identity()
    }
    pub fn token_identity(&self) -> &str {
        self.affinity.binding().token_identity()
    }
    pub fn token_generation(&self) -> u64 {
        self.affinity.binding().token_generation()
    }
    pub fn counters(&self) -> WorthQueryProviderSessionProtocolCounters {
        self.counters
    }

    pub(crate) fn commit(
        self,
        allocation_policy: worth_execution::ExecutionAllocationPolicy<'_, '_>,
    ) -> WorthQuerySessionCommitOutcome {
        self.commit_using(|provider, session| provider.commit_session(&session, allocation_policy))
    }

    /// Only the physical invocation varies; this owner still closes the exact
    /// session and interprets its actual terminal or recovery disposition.
    pub(crate) fn commit_using(
        mut self,
        physical: impl FnOnce(
            &super::super::super::super::WorthQueryGraphProviderAnchor,
            super::super::super::super::WorthQueryProviderSessionView<'_>,
        ) -> Result<
            super::super::super::super::WorthQueryProviderCommitCompletion,
            super::super::super::super::WorthQueryProviderSessionCommitStop,
        >,
    ) -> WorthQuerySessionCommitOutcome {
        let terminal_binding = self.affinity.terminal_binding();
        self.counters.called_provider();
        let invocation = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            self.affinity.session_mut().commit_using(physical)
        }));
        match invocation {
            Ok(Err(
                super::super::super::super::WorthQueryProviderSessionCommitStop::ProductStale(
                    stale,
                ),
            )) => {
                let _ = self.affinity.session_mut().abort();
                WorthQuerySessionCommitOutcome::ProductStale(stale)
            }
            Ok(Err(
                super::super::super::super::WorthQueryProviderSessionCommitStop::ProductUnpublished(
                    unpublished,
                ),
            )) => WorthQuerySessionCommitOutcome::ProductUnpublished(unpublished),
            Ok(Err(super::super::super::super::WorthQueryProviderSessionCommitStop::ProductPreparationPending(owner))) => WorthQuerySessionCommitOutcome::ProductPreparationPending(owner),
            Ok(Err(super::super::super::super::WorthQueryProviderSessionCommitStop::ProductPreparationRefused(owner))) => WorthQuerySessionCommitOutcome::ProductPreparationRefused(owner),
            Ok(Err(super::super::super::super::WorthQueryProviderSessionCommitStop::NoEffect(
                no_effect,
            ))) => WorthQuerySessionCommitOutcome::NoEffect(no_effect),
            Ok(Ok(super::super::super::super::WorthQueryProviderCommitCompletion::OutputAdoptionPrepared(adoption))) => WorthQuerySessionCommitOutcome::OutputAdoptionPrepared(adoption),
            Ok(Ok(super::super::super::super::WorthQueryProviderCommitCompletion::DryRun(discarded))) => WorthQuerySessionCommitOutcome::DryRun(discarded),
            Ok(Ok(super::super::super::super::WorthQueryProviderCommitCompletion::Committed(provider_receipt))) => WorthQuerySessionCommitOutcome::Committed(
                WorthQueryClosedProviderSessionDisposition::close(
                    provider_receipt,
                    self.counters,
                    terminal_binding,
                ),
            ),
            Ok(Err(
                super::super::super::super::WorthQueryProviderSessionCommitStop::PreEffectDenied(
                    failure,
                ),
            )) => WorthQuerySessionCommitOutcome::CommitDenied(failure.at_stage(
                WorthQueryProviderSessionProtocolStage::Commit,
                self.counters,
            )),
            Ok(Err(super::super::super::super::WorthQueryProviderSessionCommitStop::Denied(
                failure,
            ))) => WorthQuerySessionCommitOutcome::CommitRecoveryRequired(
                failure
                    .at_stage(
                        WorthQueryProviderSessionProtocolStage::Commit,
                        self.counters,
                    )
                    .with_recovery_posture(
                        WorthQueryProviderSessionRecoveryPosture::RecoveryRequired,
                    ),
            ),
            Ok(Err(super::super::super::super::WorthQueryProviderSessionCommitStop::Deferred(
                deferred,
            ))) => WorthQuerySessionCommitOutcome::CommitDeferred(deferred.at_stage(
                WorthQueryProviderSessionProtocolStage::Commit,
                self.counters,
            )),
            Ok(Err(
                super::super::super::super::WorthQueryProviderSessionCommitStop::ControlStopped(
                    stopped,
                ),
            )) => WorthQuerySessionCommitOutcome::CommitControlStopped(stopped.at_stage(
                WorthQueryProviderSessionProtocolStage::Commit,
                self.counters,
            )),
            Err(_) => WorthQuerySessionCommitOutcome::CommitRecoveryRequired(
                WorthQueryProviderSessionFailure::new(
                    WorthQueryProviderSessionDenialKind::ProviderPanicked,
                    WorthQueryProviderSessionProtocolStage::Commit,
                    "provider panicked while committing the prepared session",
                    self.counters,
                )
                .with_recovery_posture(WorthQueryProviderSessionRecoveryPosture::RecoveryRequired),
            ),
        }
    }
}

/// Crate-boundary internal port for `WorthQuerySessionBoundReadsAndEffects` commit
/// preparation. Never exported on `worth-query-execution::facade` or Host.
pub trait SessionBoundReadsCommitInternalPort<'run>: Sized {
    fn prepare_for_commit(
        self,
    ) -> Result<WorthQuerySessionPrepareOutcome<'run>, WorthQueryProviderSessionFailure>;
}

impl<'run> SessionBoundReadsCommitInternalPort<'run>
    for WorthQuerySessionBoundReadsAndEffects<'run>
{
    fn prepare_for_commit(
        self,
    ) -> Result<WorthQuerySessionPrepareOutcome<'run>, WorthQueryProviderSessionFailure> {
        Self::prepare_for_commit(self)
    }
}

/// Crate-boundary internal port for `WorthQuerySessionPrepareOutcome` commit
/// dispatch. Never exported on `worth-query-execution::facade` or Host.
pub trait SessionPrepareOutcomeInternalPort: Sized {
    fn commit(
        self,
        allocation_policy: worth_execution::ExecutionAllocationPolicy<'_, '_>,
    ) -> WorthQuerySessionCommitOutcome;

    fn commit_using(
        self,
        physical: impl FnOnce(
            &super::super::super::super::WorthQueryGraphProviderAnchor,
            super::super::super::super::WorthQueryProviderSessionView<'_>,
        ) -> Result<
            super::super::super::super::WorthQueryProviderCommitCompletion,
            super::super::super::super::WorthQueryProviderSessionCommitStop,
        >,
    ) -> WorthQuerySessionCommitOutcome;
}

impl SessionPrepareOutcomeInternalPort for WorthQuerySessionPrepareOutcome<'_> {
    fn commit(
        self,
        allocation_policy: worth_execution::ExecutionAllocationPolicy<'_, '_>,
    ) -> WorthQuerySessionCommitOutcome {
        Self::commit(self, allocation_policy)
    }

    fn commit_using(
        self,
        physical: impl FnOnce(
            &super::super::super::super::WorthQueryGraphProviderAnchor,
            super::super::super::super::WorthQueryProviderSessionView<'_>,
        ) -> Result<
            super::super::super::super::WorthQueryProviderCommitCompletion,
            super::super::super::super::WorthQueryProviderSessionCommitStop,
        >,
    ) -> WorthQuerySessionCommitOutcome {
        Self::commit_using(self, physical)
    }
}

mod court_doors_for_test;
