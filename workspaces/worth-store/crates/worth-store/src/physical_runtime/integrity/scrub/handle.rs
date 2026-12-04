use super::{cancellation::ScrubRegistration, *};
use crate::physical_runtime::record_serving::{
    residency::RecordFramePorts, CanonicalRecordReadPort, PhysicalRecordReader,
};
use crate::physical_runtime::{
    lifecycle::{LifecycleState, ObservedLifecyclePhase},
    LifecycleGeneration, RuntimeIdentity,
};
use std::sync::{atomic::Ordering, Arc, Mutex};
use std::time::Instant;

/// Opaque continuation bound to the same handle, runtime incarnation, lifecycle
/// generation and next target. It cannot retarget a request or replay a window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PhysicalIntegrityScrubResume {
    runtime: RuntimeIdentity,
    generation: LifecycleGeneration,
    handle: u64,
    next_target: usize,
}

pub struct ManagedPhysicalIntegrityScrubHandle {
    request: ManagedPhysicalIntegrityScrubRequest,
    read: CanonicalRecordReadPort,
    selected_reader: Option<PhysicalRecordReader>,
    frames: RecordFramePorts,
    lifecycle: Arc<LifecycleState>,
    registration: Arc<ScrubRegistration>,
    window: Arc<Mutex<()>>,
    runtime: RuntimeIdentity,
    generation: LifecycleGeneration,
    identity: u64,
    next_target: usize,
    paused: bool,
    clock: worth_execution::MonotonicClock,
    started: Instant,
    counters: PhysicalIntegrityScrubCounters,
    terminal: Option<ManagedPhysicalIntegrityScrubProgress>,
    validator: worth_store_physical_integrity::PhysicalIntegrityScrubValidator,
    checkpoint_source: Option<worth_store_physical_backend::InspectionSourceVersion>,
    background_ready: bool,
}

impl ManagedPhysicalIntegrityScrubHandle {
    /// Admit one bounded window through the original execution request.
    pub fn next_window_in(
        &mut self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<ManagedPhysicalIntegrityScrubProgress, worth_execution::WorkCeilingDenial> {
        use worth_execution::WorkCeilingDenial;
        let bytes = self
            .request
            .targets
            .get(self.next_target)
            .map_or(0, |target| u64::from(target.declared_bytes()));
        let (memory, _) = request.run_native_with_checkpoint(|context| {
            if context.has_accounting() {
                context
                    .checkpoint(bytes.max(1))
                    .map_err(WorkCeilingDenial::Stopped)?;
            } else {
                context.poll().map_err(WorkCeilingDenial::Stopped)?;
            }
            request.reserve_retained_memory_in_stage(context, bytes)
        })?;
        let _memory = memory?;
        request.consult()?;
        Ok(self.next_window())
    }

    pub(in crate::physical_runtime) fn start(
        clock: worth_execution::MonotonicClock,
        request: ManagedPhysicalIntegrityScrubRequest,
        owner: &PhysicalIntegrityScrubOwner,
        read: CanonicalRecordReadPort,
        selected_reader: Option<PhysicalRecordReader>,
        frames: RecordFramePorts,
        lifecycle: Arc<LifecycleState>,
        runtime: RuntimeIdentity,
    ) -> Result<Self, PhysicalIntegrityScrubRequestDenial> {
        let snapshot = lifecycle.snapshot();
        if snapshot.phase != ObservedLifecyclePhase::RecordServing {
            return Err(PhysicalIntegrityScrubRequestDenial::RuntimeClosed);
        }
        let (identity, registration) = owner.register()?;
        let counters = PhysicalIntegrityScrubCounters {
            declared_targets: request.targets.len() as u64,
            ..Default::default()
        };
        Ok(Self {
            request,
            read,
            selected_reader,
            frames,
            lifecycle,
            registration,
            window: owner.window.clone(),
            runtime,
            generation: snapshot.generation,
            identity,
            next_target: 0,
            paused: false,
            started: clock.now(),
            clock,
            counters,
            terminal: None,
            validator: worth_store_physical_integrity::PhysicalIntegrityScrubValidator::new(),
            checkpoint_source: None,
            background_ready: false,
        })
    }

    fn release_background(&mut self) {
        if self.background_ready {
            self.read.release_ready_background();
            self.background_ready = false;
        }
    }

    pub fn cancellation(&self) -> PhysicalIntegrityScrubCancellation {
        PhysicalIntegrityScrubCancellation {
            registration: self.registration.clone(),
        }
    }
    pub const fn counters(&self) -> PhysicalIntegrityScrubCounters {
        self.counters
    }
    /// Descriptive remaining acquisition scope for the outer Store diagnostic
    /// adapter. No lifecycle, media, allocation, or validation authority escapes.
    pub(crate) fn remaining_scope(
        &self,
    ) -> (
        worth_store_physical_format::store_namespace::StableStoreIdentity,
        std::time::Duration,
        &[PhysicalIntegrityScrubTarget],
    ) {
        (
            self.request.store,
            self.request.deadline,
            &self.request.targets[self.next_target.min(self.request.targets.len())..],
        )
    }
    pub fn pause(&mut self) -> PhysicalIntegrityScrubResume {
        self.paused = true;
        PhysicalIntegrityScrubResume {
            runtime: self.runtime,
            generation: self.generation,
            handle: self.identity,
            next_target: self.next_target,
        }
    }
    pub fn resume(
        &mut self,
        token: PhysicalIntegrityScrubResume,
    ) -> Result<(), PhysicalIntegrityScrubRequestDenial> {
        if self.terminal.is_some()
            || !self.paused
            || token.runtime != self.runtime
            || token.generation != self.generation
            || token.handle != self.identity
            || token.next_target != self.next_target
            || self.gate().is_some()
        {
            return Err(PhysicalIntegrityScrubRequestDenial::RuntimeScopeMismatch);
        }
        self.paused = false;
        Ok(())
    }

    /// Pulls at most one bounded observation. There is no hidden result queue,
    /// callback validator, preloaded snapshot, or detached background worker.
    pub fn next_window(&mut self) -> ManagedPhysicalIntegrityScrubProgress {
        if let Some(terminal) = self.terminal {
            return terminal;
        }
        if let Some(terminal) = self.gate() {
            return self.finish(terminal);
        }
        if self.paused {
            return ManagedPhysicalIntegrityScrubProgress::Paused;
        }
        if self.next_target == self.request.targets.len() {
            let outcome = if self.counters.indeterminate_windows
                + self.counters.unknown_windows
                + self.counters.unsupported_windows
                == 0
            {
                ManagedPhysicalIntegrityScrubProgress::Completed(self.counters)
            } else {
                ManagedPhysicalIntegrityScrubProgress::Indeterminate(self.counters)
            };
            return self.finish(outcome);
        }
        let window = self.window.clone();
        let _permit = match window.try_lock() {
            Ok(permit) => permit,
            Err(std::sync::TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => {
                return self.defer(PhysicalIntegrityScrubDeferral::AnotherWindowActive)
            }
        };
        if let Some(terminal) = self.gate() {
            return self.finish(terminal);
        }
        let target = self.request.targets[self.next_target];
        let allocation = match self.frames.begin_operation(
            worth_store_buffer_pool::PhysicalOperationAllocationScope::Scrub,
            std::num::NonZeroU64::new(target.declared_bytes() as u64)
                .expect("bounded nonempty target"),
        ) {
            Ok(allocation) => allocation,
            Err(_) => return self.defer(PhysicalIntegrityScrubDeferral::Allocation),
        };
        self.counters.peak_allocation_bytes =
            self.counters.peak_allocation_bytes.max(allocation.bytes());
        let mut destination = vec![0; target.declared_bytes() as usize].into_boxed_slice();
        if matches!(
            target.source(),
            PhysicalIntegrityScrubSource::SelectedRecord(_)
        ) {
            if !self.background_ready {
                self.read.note_ready_background();
                self.background_ready = true;
            }
            let reader = self
                .selected_reader
                .as_ref()
                .expect("selected targets require protected reader");
            let (scope, outcome, validation_counters, acquired) =
                match super::selected_record::inspect(
                    reader,
                    target,
                    &mut destination,
                    self.clock.now().duration_since(self.started) >= self.request.deadline,
                ) {
                    Ok(window) => window,
                    Err(cause) => {
                        drop(allocation);
                        self.release_background();
                        return self.defer(cause);
                    }
                };
            self.counters.acquired_bytes += acquired;
            let observation = super::window_inspection::finish(
                self.next_target as u64,
                scope,
                None,
                outcome,
                validation_counters,
                &mut self.counters,
            );
            drop(allocation);
            self.next_target += 1;
            self.release_background();
            return ManagedPhysicalIntegrityScrubProgress::WindowInspected(observation);
        }
        if !self.background_ready {
            self.read.note_ready_background();
            self.background_ready = true;
        }
        let evidence = match self
            .read
            .inspect(target.media_range().expect("raw target"), destination)
        {
            Ok(evidence) => evidence,
            Err(cause) => {
                drop(allocation);
                return self.defer(PhysicalIntegrityScrubDeferral::SchedulerOrDependency(cause));
            }
        };
        let observation = super::window_inspection::inspect(
            self.next_target as u64,
            target.scope(),
            evidence,
            self.clock.now().duration_since(self.started) >= self.request.deadline,
            &mut self.counters,
            &mut self.validator,
            &mut self.checkpoint_source,
        );
        drop(allocation);
        self.next_target += 1;
        // This quantum was dispatched. The next pull queues its own head, so
        // foreground work between windows is not held for a quantum nobody has
        // requested. A capacity-deferred pull keeps the head until it runs.
        self.release_background();
        // A cancellation arriving after I/O preserves this real completed window.
        // The next pull emits the terminal state with the same counters.
        ManagedPhysicalIntegrityScrubProgress::WindowInspected(observation)
    }

    fn gate(&self) -> Option<ManagedPhysicalIntegrityScrubProgress> {
        use ManagedPhysicalIntegrityScrubProgress as Progress;
        let snapshot = self.lifecycle.snapshot();
        if self.registration.closed.load(Ordering::Acquire)
            || snapshot.phase != ObservedLifecyclePhase::RecordServing
        {
            return Some(Progress::Closed(self.counters));
        }
        if snapshot.generation != self.generation {
            return Some(Progress::StaleRuntimeGeneration(self.counters));
        }
        if self.registration.cancelled.load(Ordering::Acquire) {
            return Some(Progress::Cancelled(self.counters));
        }
        if self.clock.now().duration_since(self.started) >= self.request.deadline {
            return Some(Progress::DeadlineExceeded(self.counters));
        }
        None
    }
    fn defer(
        &mut self,
        cause: PhysicalIntegrityScrubDeferral,
    ) -> ManagedPhysicalIntegrityScrubProgress {
        self.counters.deferred_windows = self.counters.deferred_windows.saturating_add(1);
        ManagedPhysicalIntegrityScrubProgress::Deferred(cause)
    }
    fn finish(
        &mut self,
        terminal: ManagedPhysicalIntegrityScrubProgress,
    ) -> ManagedPhysicalIntegrityScrubProgress {
        self.request.targets = Box::new([]);
        self.checkpoint_source = None;
        self.selected_reader.take();
        self.release_background();
        self.registration.finished.store(true, Ordering::Release);
        self.terminal = Some(terminal);
        terminal
    }
}

impl Drop for ManagedPhysicalIntegrityScrubHandle {
    fn drop(&mut self) {
        self.release_background();
        self.registration.finished.store(true, Ordering::Release);
    }
}
