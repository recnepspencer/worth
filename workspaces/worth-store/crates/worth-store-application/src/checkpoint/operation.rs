//! One actual Home checkpoint owner serves manual and automatic advancement.
mod controls_for_test;
mod upkeep_source;
use super::{
    owner::HomeCheckpointOwner, ApplicationHomeCheckpoint as Summary,
    ApplicationHomeCheckpointDenial as Denial, ApplicationHomeCheckpointLimits,
};
use std::sync::Arc;
pub(super) use upkeep_source::{BacklogSource, UpkeepSource};
use worth_execution::ExecutionRequest;
use worth_runtime_world::facade::WorldCheckpointPort;
use worth_store::physical_runtime::ServingPhysicalRuntime;
use worth_store_relational::RelationalSectionCompleteCheckpointPreparation;

/// A Home-issued operation, never a Home lifecycle or Native service owner.
/// Actual pending work remains in the SAME Home checkpoint owner on refusal.
/// The Native and World preparation ports are weak; this value cannot reopen them.
pub struct ApplicationHomeCheckpointOperation {
    serving: Arc<ServingPhysicalRuntime>,
    owner: Arc<HomeCheckpointOwner>,
    world: WorldCheckpointPort,
    signal: worth_signal::facade::durability::SignalAuthoredCheckpointPort,
    native: RelationalSectionCompleteCheckpointPreparation,
    limits: ApplicationHomeCheckpointLimits,
}
/// Original operation metadata after its actual serving alias is discharged.
pub struct RetiredApplicationHomeCheckpointOperation {
    _owner: Arc<HomeCheckpointOwner>,
    _world: WorldCheckpointPort,
    _signal: worth_signal::facade::durability::SignalAuthoredCheckpointPort,
    _native: RelationalSectionCompleteCheckpointPreparation,
    _limits: ApplicationHomeCheckpointLimits,
}
impl std::fmt::Debug for RetiredApplicationHomeCheckpointOperation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("RetiredApplicationHomeCheckpointOperation")
    }
}
impl std::fmt::Debug for ApplicationHomeCheckpointOperation {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("ApplicationHomeCheckpointOperation")
    }
}
impl ApplicationHomeCheckpointOperation {
    /// Admit this Home's automatic allowance before Host service begins.
    /// The same worker also serves close without a Query-specific registration.
    /// `BackgroundBounded` limits also start the Home's one upkeep thread.
    pub fn install_home_checkpoint_maintenance(&self) -> Result<(), Denial> {
        self.owner.maintenance.install(self, self.limits)
    }
    pub fn checkpoint_maintenance_is_active(&self) -> bool {
        self.owner.maintenance.is_active()
    }
    /// Stop and join this Home's background upkeep, draining its in-flight
    /// checkpoint, before Home retirement. Later automatic upkeep on this
    /// Home runs synchronously; a panicked worker is refused here.
    pub fn retire_checkpoint_maintenance(&self) -> Result<(), Denial> {
        self.owner.maintenance.retire_upkeep()
    }
    /// Automatic upkeep uses the Home's allowance. Only a caller parked at
    /// the WAL backpressure bound consults its own cancellation and deadline.
    /// When the retained exact inspection proves nothing is pending or due,
    /// no worker is woken and no journal is read: the result is `None`.
    ///
    /// With background upkeep the due checkpoint runs on the Home's upkeep
    /// thread and the result is `None`; this call waits only while uncovered
    /// WAL is at the hard backpressure bound. Otherwise the checkpoint runs
    /// before return and its summary is the result.
    pub fn automatic_checkpoint_maintenance(
        &self,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<Option<Summary>, Denial> {
        let upkeep = self.owner.maintenance.upkeep();
        // The Home's backlog drainer publishes the WAL-first committed
        // backlog at the soft bound, beside any checkpoint upkeep runs.
        if let Some(upkeep) = upkeep.as_ref()
            && self.serving.committed_backlog_drain_due()
        {
            upkeep.request_drain()?;
        }
        if !self.owner.maintenance.is_active()
            && self.native.cold_storage_reads().is_some()
            && self
                .owner
                .advancement_is_not_due(&self.serving, &self.world, self.limits)
        {
            self.owner.maintenance.health()?;
            if let Some(upkeep) = upkeep {
                upkeep.check_health()?;
            }
            return Ok(None);
        }
        if let Some(upkeep) = upkeep {
            upkeep.wake(request, || self.owner.uncovered_wal_bytes(&self.serving))?;
            return Ok(None);
        }
        self.owner.maintenance.advance(self, self.limits)
    }
    /// The serving runtime's one background drain delegation.
    pub(in crate::checkpoint) fn delegate_committed_backlog_drain(
        &self,
    ) -> Option<worth_store::physical_runtime::CommittedBacklogDrainLease> {
        self.serving.delegate_committed_backlog_drain()
    }
    /// Each upkeep cycle first publishes a WAL-first backlog still at the soft
    /// bound, beside commits, so its stop is terminal for upkeep too.
    pub(in crate::checkpoint) fn publish_committed_backlog(&self) -> Result<(), Denial> {
        // Below the soft bound the checkpoint, if one is due, publishes the
        // chain itself; a drain would only add a root publication per cycle.
        if !self.serving.committed_backlog_drain_due() {
            return Ok(());
        }
        self.serving
            .publish_committed_backlog()
            .map(drop)
            .map_err(|failure| {
                Denial::Maintenance(
                    super::ApplicationHomeCheckpointMaintenanceDenial::CommittedBacklog(failure),
                )
            })
    }
    #[cfg(test)]
    pub(crate) fn panic_next_upkeep_cycle(&self) {
        if let Some(upkeep) = self.owner.maintenance.upkeep() {
            upkeep.panic_next_cycle();
        }
    }
    /// See `UpkeepSignal::hold_next_cycle`.
    #[cfg(test)]
    pub(crate) fn hold_next_upkeep_cycle(&self) -> impl Fn() -> (bool, bool) + use<> {
        let upkeep = self.owner.maintenance.upkeep();
        upkeep.expect("background upkeep").hold_next_cycle()
    }
    pub(crate) fn checkpoint_for_close(&self) -> Result<Summary, Denial> {
        self.owner.maintenance.capture(self, self.limits)
    }
    pub(crate) fn retire_for_home(
        self,
        owner: &Arc<ServingPhysicalRuntime>,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<RetiredApplicationHomeCheckpointOperation, (Self, crate::ApplicationHomeCloseDenial)>
    {
        if !Arc::ptr_eq(&self.serving, owner) {
            return Err((
                self,
                crate::ApplicationHomeCloseDenial::ForeignCheckpointOperation,
            ));
        }
        if let Err(cause) = request.consult() {
            return Err((self, crate::ApplicationHomeCloseDenial::Execution(cause)));
        }
        let Self {
            serving,
            owner,
            world,
            signal,
            native,
            limits,
        } = self;
        // The matching borrowed Home Arc guarantees nonfinal local release.
        drop(serving);
        Ok(RetiredApplicationHomeCheckpointOperation {
            _owner: owner,
            _world: world,
            _signal: signal,
            _native: native,
            _limits: limits,
        })
    }
    pub(crate) fn new(
        serving: Arc<ServingPhysicalRuntime>,
        owner: Arc<HomeCheckpointOwner>,
        world: WorldCheckpointPort,
        signal: worth_signal::facade::durability::SignalAuthoredCheckpointPort,
        native: RelationalSectionCompleteCheckpointPreparation,
        limits: ApplicationHomeCheckpointLimits,
    ) -> Self {
        Self {
            serving,
            owner,
            world,
            signal,
            native,
            limits,
        }
    }

    pub fn checkpoint(&self, request: &ExecutionRequest<'_, '_>) -> Result<Summary, Denial> {
        self.checkpoint_global(request)?;
        super::journey::checkpoint(
            &self.serving,
            &self.owner,
            Some(&self.world),
            Some(&self.signal),
            request,
            |home, through, digest, staging, records| {
                self.native
                    .prepare_home(home, through, digest, staging, records, request)
            },
            None,
            None,
            None,
        )
    }
    /// The checkpoint Home close takes: no space reclamation follows it.
    pub(crate) fn checkpoint_without_reclaim(
        &self,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<Summary, Denial> {
        self.checkpoint_global(request)?;
        super::journey::without_reclaim(
            &self.serving,
            &self.owner,
            Some(&self.world),
            Some(&self.signal),
            request,
            |home, through, digest, staging, records| {
                self.native
                    .prepare_home(home, through, digest, staging, records, request)
            },
            None,
            None,
            None,
        )
    }
    /// The actual operation owns this passive observer through its selected
    /// boundary. It grants neither selection nor acknowledgement authority.
    pub fn checkpoint_with_native_ack_observer_for_test(
        &self,
        request: &ExecutionRequest<'_, '_>,
        observer: Box<dyn Fn() + Send + Sync>,
    ) -> Result<Summary, Denial> {
        super::journey::checkpoint(
            &self.serving,
            &self.owner,
            Some(&self.world),
            Some(&self.signal),
            request,
            |home, through, digest, staging, records| {
                self.native
                    .prepare_home(home, through, digest, staging, records, request)
            },
            None,
            Some(observer.as_ref()),
            None,
        )
    }
    pub fn recover_checkpoint(
        &self,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<Summary, Denial> {
        super::journey::recover(&self.serving, &self.owner, request)
    }

    fn checkpoint_global(&self, request: &ExecutionRequest<'_, '_>) -> Result<(), Denial> {
        if let Some(global) = self
            .owner
            .global_relational
            .get()
            .and_then(std::sync::Weak::upgrade)
        {
            global
                .checkpoint(request)
                .map_err(|cause| Denial::Global(Box::new(cause)))?;
        }
        Ok(())
    }
    /// Run only actual due work, or resume the original accepted attempt.
    /// Failure is retained by that attempt or remains due in actual journal tails;
    /// it never becomes a separate error ledger or a replacement business result.
    pub fn after_advancement(
        &self,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<Option<Summary>, Denial> {
        request.consult().map_err(Denial::Execution)?;
        if self.owner.pending().is_some() {
            return self.recover_checkpoint(request).map(Some);
        }
        if self.owner.is_discard_unresolved() {
            return Err(Denial::DiscardUnresolved);
        }
        if self.owner.is_derived_discarded() {
            return Err(Denial::DerivedStateDiscarded);
        }
        let commit_reads = self
            .native
            .cold_storage_reads()
            .ok_or(Denial::Native(
                worth_store_relational::RelationalSectionCheckpointDenial::OwnerUnavailable,
            ))?
            .commit_reads;
        // A wake to drain the committed backlog lands here without the
        // commit-side memo check: the retained exact inspection still proves
        // nothing due without walking every uncovered journal entry again.
        if self
            .owner
            .advancement_is_not_due(&self.serving, &self.world, self.limits)
        {
            return Ok(None);
        }
        let observed = super::inspection::inspect(
            &self.serving,
            &self.owner,
            &self.world,
            self.limits,
            commit_reads,
            request,
        )?;
        if !observed.due {
            return Ok(None);
        }
        self.checkpoint(request).map(Some)
    }

    pub(super) fn storage_budget(&self) -> worth_store::physical_runtime::StorageBudgetEnvelope {
        self.serving.storage_budget()
    }
}
