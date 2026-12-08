use std::sync::{Arc, Condvar, Mutex, Weak};

use crate::physical_runtime::{
    record_serving::ServingHealth, LifecycleGeneration, PhysicalExecutorCommand,
    PhysicalWorkBatchDenial, PhysicalWorkExecutionBatchOutcome, PhysicalWorkExecutionOutcome,
    PhysicalWorkPreEffectDenial,
};

use super::{PhysicalWorkExecutor, PhysicalWorkReadinessOwner};
use crate::physical_runtime::work::PhysicalWorkSubmissionOwner;

pub(in crate::physical_runtime) struct PhysicalStoreWorkRuntime {
    clock: worth_execution::MonotonicClock,
    pub(in crate::physical_runtime) submission: PhysicalWorkSubmissionOwner,
    pub(in crate::physical_runtime) readiness: PhysicalWorkReadinessOwner,
    pub(in crate::physical_runtime) executor: PhysicalWorkExecutor,
    pub(in crate::physical_runtime) health: ServingHealth,
    pub(in crate::physical_runtime) recovery:
        Arc<crate::physical_runtime::work::PhysicalEffectRecoveryInventory>,
    gate: Arc<PhysicalExecutionGate>,
}

#[derive(Clone)]
pub struct PhysicalWorkExecution {
    fence: Option<Arc<crate::physical_runtime::shutdown::ShutdownFence>>,
    runtime: Weak<PhysicalStoreWorkRuntime>,
    gate: Arc<PhysicalExecutionGate>,
    generation: LifecycleGeneration,
}

struct PhysicalExecutionGate {
    state: Mutex<PhysicalExecutionGateState>,
    changed: Condvar,
}

struct PhysicalExecutionGateState {
    accepting: bool,
    active: usize,
    #[cfg(feature = "certification-test-authority")]
    drain_waiting: bool,
}

pub(in crate::physical_runtime) struct PhysicalExecutionCall {
    gate: Arc<PhysicalExecutionGate>,
    _operation: Option<crate::physical_runtime::shutdown::OwnedInFlightOpGuard>,
}

impl PhysicalStoreWorkRuntime {
    pub(super) fn new(
        clock: worth_execution::MonotonicClock,
        submission: PhysicalWorkSubmissionOwner,
        readiness: PhysicalWorkReadinessOwner,
        executor: PhysicalWorkExecutor,
        health: ServingHealth,
        recovery: crate::physical_runtime::work::PhysicalEffectRecoveryInventory,
    ) -> Arc<Self> {
        Arc::new(Self {
            clock,
            submission,
            readiness,
            executor,
            health,
            recovery: Arc::new(recovery),
            gate: Arc::new(PhysicalExecutionGate {
                state: Mutex::new(PhysicalExecutionGateState {
                    accepting: true,
                    active: 0,
                    #[cfg(feature = "certification-test-authority")]
                    drain_waiting: false,
                }),
                changed: Condvar::new(),
            }),
        })
    }

    pub(in crate::physical_runtime) fn clock(&self) -> &worth_execution::MonotonicClock {
        &self.clock
    }

    pub(in crate::physical_runtime) fn execution(
        runtime: &Arc<Self>,
        generation: LifecycleGeneration,
    ) -> PhysicalWorkExecution {
        PhysicalWorkExecution {
            fence: None,
            runtime: Arc::downgrade(runtime),
            gate: Arc::clone(&runtime.gate),
            generation,
        }
    }

    pub(in crate::physical_runtime) fn stop_execution_admission(&self) {
        let mut state = self
            .gate
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        state.accepting = false;
        self.submission.stop_admission();
    }

    pub(in crate::physical_runtime) fn await_execution_calls(&self) {
        let mut state = self
            .gate
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        while state.active != 0 {
            #[cfg(feature = "certification-test-authority")]
            {
                state.drain_waiting = true;
                self.gate.changed.notify_all();
            }
            state = self
                .gate
                .changed
                .wait(state)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
        }
        #[cfg(feature = "certification-test-authority")]
        {
            state.drain_waiting = false;
        }
    }
}

impl PhysicalWorkExecution {
    pub(in crate::physical_runtime) fn owns_runtime(
        &self,
        runtime: &Weak<PhysicalStoreWorkRuntime>,
    ) -> bool {
        self.runtime.ptr_eq(runtime)
    }

    pub(in crate::physical_runtime) fn fenced(
        mut self,
        fence: &Arc<crate::physical_runtime::shutdown::ShutdownFence>,
    ) -> Self {
        self.fence = Some(fence.clone());
        self
    }

    #[cfg(feature = "certification-test-authority")]
    pub(in crate::physical_runtime) fn await_read_call_drain(
        &self,
        timeout: std::time::Duration,
    ) -> bool {
        if let Some(fence) = &self.fence {
            return fence.await_observed_drain(timeout);
        }
        let state = self.gate.state.lock().unwrap_or_else(|p| p.into_inner());
        let (state, _) = self
            .gate
            .changed
            .wait_timeout_while(state, timeout, |state| !state.drain_waiting)
            .unwrap_or_else(|p| p.into_inner());
        state.drain_waiting
    }
    pub(in crate::physical_runtime) fn bind_projection_failure(
        &self,
    ) -> super::PhysicalProjectionFailureCapability {
        super::PhysicalProjectionFailureCapability::bind(self.runtime.clone())
    }

    pub fn execute_physical_work(
        &self,
        command: PhysicalExecutorCommand,
    ) -> Result<PhysicalWorkExecutionOutcome, PhysicalWorkPreEffectDenial> {
        self.execute_physical_work_with_call(command)
            .map(|(outcome, _call)| outcome)
    }

    /// Keeps shutdown joined to a media effect until its caller publishes the receipt.
    pub(in crate::physical_runtime) fn execute_physical_work_with_call(
        &self,
        command: PhysicalExecutorCommand,
    ) -> Result<(PhysicalWorkExecutionOutcome, PhysicalExecutionCall), PhysicalWorkPreEffectDenial>
    {
        self.execute_admitted(command, PhysicalStoreWorkRuntime::execute_physical_work)
    }

    /// Executes work for its settled physical evidence alone.
    pub(in crate::physical_runtime) fn execute_physical_work_settled(
        &self,
        command: PhysicalExecutorCommand,
    ) -> Result<crate::physical_runtime::SettledPhysicalWork, PhysicalWorkPreEffectDenial> {
        self.execute_admitted(command, |runtime, command| {
            runtime
                .execute_physical_work(command)
                .map(PhysicalWorkExecutionOutcome::into_settled)
        })
        .map(|(outcome, _call)| outcome)
    }

    fn execute_admitted<T>(
        &self,
        command: PhysicalExecutorCommand,
        execute: impl FnOnce(
            &PhysicalStoreWorkRuntime,
            PhysicalExecutorCommand,
        ) -> Result<T, PhysicalWorkPreEffectDenial>,
    ) -> Result<(T, PhysicalExecutionCall), PhysicalWorkPreEffectDenial> {
        let call = self.admit_call()?;
        let runtime = self
            .runtime
            .upgrade()
            .ok_or(PhysicalWorkPreEffectDenial::AdmissionStopped)?;
        self.require_current_command(&command)?;
        let outcome = execute(&runtime, command)?;
        drop(runtime);
        Ok((outcome, call))
    }

    fn require_current_command(
        &self,
        command: &PhysicalExecutorCommand,
    ) -> Result<(), PhysicalWorkPreEffectDenial> {
        if command.intent().identity().generation().lifecycle() == self.generation {
            Ok(())
        } else {
            Err(PhysicalWorkPreEffectDenial::StaleGeneration)
        }
    }

    pub fn execute_physical_work_batch(
        &self,
        commands: Box<[PhysicalExecutorCommand]>,
    ) -> PhysicalWorkExecutionBatchOutcome {
        let call = match self.admit_call() {
            Ok(call) => call,
            Err(denial) => return deny_batch_before_effect(commands, denial),
        };
        let Some(runtime) = self.runtime.upgrade() else {
            drop(call);
            return deny_batch_before_effect(
                commands,
                PhysicalWorkPreEffectDenial::AdmissionStopped,
            );
        };
        let outcome = runtime.execute_physical_work_batch(commands, self.generation);
        drop(runtime);
        drop(call);
        outcome
    }

    pub(in crate::physical_runtime) fn admit_call(
        &self,
    ) -> Result<PhysicalExecutionCall, PhysicalWorkPreEffectDenial> {
        let operation = self
            .fence
            .as_ref()
            .map(|fence| fence.enter_owned())
            .transpose()
            .map_err(|_| PhysicalWorkPreEffectDenial::AdmissionStopped)?;
        let mut state = self
            .gate
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if !state.accepting {
            return Err(PhysicalWorkPreEffectDenial::AdmissionStopped);
        }
        // Stop/drain uses this same mutex. Never create an uncounted strong
        // runtime reference while shutdown may consume the final owner.
        let runtime = self
            .runtime
            .upgrade()
            .ok_or(PhysicalWorkPreEffectDenial::AdmissionStopped)?;
        if runtime.submission.generation() != self.generation {
            return Err(PhysicalWorkPreEffectDenial::StaleGeneration);
        }
        state.active = state.active.saturating_add(1);
        drop(runtime);
        Ok(PhysicalExecutionCall {
            gate: Arc::clone(&self.gate),
            _operation: operation,
        })
    }
}

impl Drop for PhysicalExecutionCall {
    fn drop(&mut self) {
        let mut state = self
            .gate
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        state.active = state.active.saturating_sub(1);
        self.gate.changed.notify_all();
    }
}

fn deny_batch_before_effect(
    commands: Box<[PhysicalExecutorCommand]>,
    denial: PhysicalWorkPreEffectDenial,
) -> PhysicalWorkExecutionBatchOutcome {
    PhysicalWorkExecutionBatchOutcome::new(
        Vec::new(),
        commands
            .into_vec()
            .into_iter()
            .map(|command| PhysicalWorkBatchDenial::new(command.intent().identity(), denial))
            .collect(),
    )
}
#[cfg(test)]
#[path = "work_runtime_inline_type_budget.rs"]
pub(crate) mod inline_type_budget;
