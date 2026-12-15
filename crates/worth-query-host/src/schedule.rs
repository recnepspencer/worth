//! Schedules: a definition lands with the action that writes it
//! ([`Draft::schedule`](crate::Draft::schedule)); each firing is one
//! atomic commit of the handler the home was built with, run as the
//! principal that defined the schedule, together with the frontier it
//! advances and the effects it sends. Time is the home's clock, so a
//! manual clock drives every firing deterministically; nothing sleeps.

use std::sync::Arc;

use worth_home::{Fired, Occurrence, Receipt, ScheduleTick};
use worth_id::{BranchId, EntityId};
use worth_query_decl::WorthAction;
use worth_relational::SchedulePosture;
use worth_signal::Tick;

use crate::home::{Core, Handler, Home, ScheduleRegistry};
use crate::lifecycle::FrontDoorOp;
use crate::write::{action_id, schedulable, write_in, Draft};
use crate::Error;

impl ScheduleRegistry {
    /// Registers `handler` as what every schedule of action `A` does when
    /// it fires: writes as the defining principal, confined to the rows
    /// `A` declares, sending effects only when `A`'s posture is external.
    pub(crate) fn register<P: 'static, A: WorthAction>(
        &mut self,
        handler: impl Fn(&mut Draft<'_, P, A>, &Occurrence) -> Result<(), Error> + Send + Sync + 'static,
    ) {
        let decl = A::ACTION;
        let run: Handler = Arc::new(move |core, tx, occurrence| {
            // The spine binds the principal that defined this schedule on
            // this branch before the handler runs; the write door's view
            // discloses to it.
            let view = tx.view()?;
            write_in(core, (tx, &view), Some(&decl), |d| handler(d, occurrence)).map(|_| ())
        });
        self.handlers.insert(action_id(&decl), (decl, run));
    }

    /// Refuses a handler for an action no schedule may fire
    /// ([`schedulable`]), before the home opens.
    pub(crate) fn admit(&self) -> Result<(), Error> {
        (self.handlers.values()).try_for_each(|(decl, _)| schedulable(decl))
    }

    /// Gives the spine every handler, each reaching the home weakly so the
    /// home's own registry never keeps it open.
    pub(crate) fn install(&self, core: &Arc<Core>) -> Result<(), Error> {
        for (&id, (_, handler)) in &self.handlers {
            let handler = Arc::downgrade(handler);
            let home = Arc::downgrade(core);
            core.rel.register_action(id, move |tx, occurrence| {
                let core = home.upgrade().ok_or(worth_relational::Error::HomeClosed)?;
                let handler = handler
                    .upgrade()
                    .ok_or(worth_relational::Error::UnknownAction(id))?;
                let run = || handler(&core, tx, occurrence);
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(run))
                    .unwrap_or_else(|_| Err(worth_exec::Error::WorkerPanicked { index: 0 }.into()))
                    .map_err(|error| core.schedule_fault(id, error))
            })?;
        }
        Ok(())
    }
}

impl Core {
    fn begin_tick(&self) -> Result<std::sync::MutexGuard<'_, ()>, Error> {
        use std::sync::TryLockError;
        let guard = match self.ticking.try_lock() {
            Ok(guard) => guard,
            Err(TryLockError::Poisoned(poison)) => poison.into_inner(),
            Err(TryLockError::WouldBlock) => return Err(Error::Contended { attempts: 1 }),
        };
        self.fault.lock()?.take();
        Ok(guard)
    }

    fn take_fault(&self, error: worth_relational::Error) -> Error {
        self.fault
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .take()
            .unwrap_or_else(|| error.into())
    }

    fn report_schedule(
        &self,
        tick: &mut ScheduleTick<'_, Error>,
        first: &mut Option<Error>,
        id: EntityId,
        error: worth_relational::Error,
    ) {
        if error.is_fatal() {
            // A fatal error also ends the tick. Keep the original for its caller.
            if let Some(on_error) = &mut tick.on_error {
                let fault = self.fault.lock().unwrap_or_else(|p| p.into_inner()).clone();
                on_error(id, fault.unwrap_or_else(|| error.into()));
            }
            return;
        }
        let cause = self.take_fault(error);
        if let Some(on_error) = &mut tick.on_error {
            on_error(id, cause);
        } else {
            first.get_or_insert(cause);
        }
    }

    pub(crate) fn schedule_result(
        result: Result<Vec<Fired>, Error>,
        failures: Vec<(EntityId, Error)>,
    ) -> Result<(), Error> {
        if failures.is_empty() {
            result.map(drop)
        } else {
            // Fatal definitions are already the last identified failure.
            Err(Error::ScheduleFailures(failures))
        }
    }
}

impl<P> Home<P> {
    /// Primaries start running. Separate environment Homes start paused.
    pub fn schedule_posture(&self) -> Result<SchedulePosture, Error> {
        self.core.admit(FrontDoorOp::Schedules)?;
        Ok(self.core.rel.schedule_posture()?)
    }

    /// Changes timer admission durably without enabling any provider.
    pub fn set_schedule_posture(&self, posture: SchedulePosture) -> Result<Receipt, Error> {
        self.core.admit(FrontDoorOp::Schedules)?;
        Ok(self.core.rel.set_schedule_posture(posture)?)
    }

    /// Fires every occurrence of `branch`'s schedules due by the home's
    /// clock now, each as its own commit; a firing whose defining
    /// principal may no longer see a row its handler reads, or write what
    /// it writes, is refused terminally and recorded as such, and the
    /// branch's other schedules still fire.
    ///
    /// A bare branch returns the first recoverable error only when no firing
    /// landed. Supply a [`ScheduleTick`] to receive each failed schedule and
    /// its cause separately from the receipts. Fatal errors stop the turn.
    pub fn tick_schedules<'a>(
        &self,
        tick: impl Into<ScheduleTick<'a, Error>>,
    ) -> Result<Vec<Fired>, Error> {
        self.core.admit(FrontDoorOp::Schedules)?;
        // A publication wake can re-enter. Only the outer turn may consume
        // handler faults. The mutex protects no data that a panic can spoil.
        let _ticking = self.core.begin_tick()?;
        let mut tick = tick.into();
        let mut first = None;
        let fired = self
            .core
            .rel
            .fire_due(ScheduleTick {
                branch: tick.branch,
                on_error: Some(&mut |id, error| {
                    self.core.report_schedule(&mut tick, &mut first, id, error)
                }),
            })
            .map_err(|error| self.core.take_fault(error))?;
        if fired.is_empty()
            && let Some(error) = first
        {
            return Err(error);
        }
        Ok(fired)
    }

    /// A new schedule needs an immediate tick to persist its origin.
    /// Otherwise return the first outstanding occurrence on `branch`.
    pub fn next_wake(&self, branch: BranchId) -> Result<Option<Tick>, Error> {
        self.core.admit(FrontDoorOp::Schedules)?;
        Ok(self.core.rel.next_wake(branch)?)
    }
}

impl Error {
    /// Propagate the actual fatal leaf through the spine while keeping
    /// the host's entire error, including nested schedule identities.
    pub(crate) fn fatal_schedule_cause(&self) -> Option<worth_relational::Error> {
        if let Self::ScheduleFailures(failures) = self {
            return failures
                .iter()
                .find_map(|(_, cause)| cause.fatal_schedule_cause());
        }
        if let Self::Store(error) = self
            && self.is_fatal()
        {
            return Some(worth_relational::Error::Store((**error).clone()));
        }
        if let Self::Relational(error) = self
            && error.is_fatal()
        {
            return Some((**error).clone());
        }
        None
    }

    /// Both transactional conflicts and contention are retryable.
    /// Schedule failures back off even when the cause is a conflict.
    pub fn is_conflict(&self) -> bool {
        matches!(self, Self::ScheduleFailures(failures) if matches!(failures.as_slice(), [(_, cause)] if cause.is_conflict()))
            || matches!(self, Self::Relational(e) if matches!(**e, worth_relational::Error::Conflict(_)))
            || matches!(self, Self::Contended { .. })
    }
    /// The home can no longer serve requests.
    pub fn is_fatal(&self) -> bool {
        use worth_store::Error as Store;
        matches!(self, Self::Store(e) if matches!(**e, Store::Crashed | Store::Poisoned))
            || matches!(self, Self::Relational(e) if e.is_fatal())
            || matches!(self, Self::ScheduleFailures(failures) if failures.iter().any(|(_, cause)| cause.is_fatal()))
    }
}
