//! Schedules: a definition lands with the action that writes it
//! ([`Draft::schedule`](crate::Draft::schedule)); each firing is one
//! atomic commit of the handler the home was built with, run as the
//! principal that defined the schedule, together with the frontier it
//! advances and the effects it sends. Time is the home's clock, so a
//! manual clock drives every firing deterministically; nothing sleeps.

use std::cell::RefCell;
use std::collections::btree_map::Entry;
use std::sync::Arc;

use worth_home::{Fired, Firing, Occurrence, Receipt, ScheduleTick};
use worth_id::{BranchId, EntityId};
use worth_query_decl::lowering::WorthAction;
use worth_relational::{SchedulePosture, Tx};
use worth_signal::Tick;

use crate::home::{Core, Handler, Home, ScheduleRegistry};
use crate::write::{action_id, schedulable, write_in, Draft};
use crate::Error;

impl ScheduleRegistry {
    /// Registers `handler` as what every schedule of action `A` does when
    /// it fires: writes as the defining principal, confined to the rows
    /// `A` declares, sending effects only when `A`'s posture is external.
    pub(crate) fn register<
        P: 'static,
        A: WorthAction<Basis = worth_query_decl::lowering::Latest>,
    >(
        &mut self,
        handler: impl Fn(&mut Draft<'_, P, A>, &Occurrence) -> Result<(), Error> + Send + Sync + 'static,
    ) {
        let decl = A::ACTION;
        let Entry::Vacant(slot) = self.handlers.entry(action_id(&decl)) else {
            self.twice.get_or_insert(decl.name());
            return;
        };
        let run: Handler = Arc::new(move |core, tx, occurrence| {
            // The spine binds the principal that defined this schedule on
            // this branch before the handler runs; the write door's view
            // discloses to it.
            let view = tx.view()?;
            write_in(core, (tx, &view), Some(&decl), |d| handler(d, occurrence)).map(|_| ())
        });
        slot.insert((decl, run));
    }

    /// Refuses duplicate handlers and actions no schedule may fire.
    pub(crate) fn admit(&self) -> Result<(), Error> {
        if let Some(action) = self.twice {
            return Err(Error::unsupported(
                action,
                "schedule handler already registered",
            ));
        }
        (self.handlers.values()).try_for_each(|(decl, _)| schedulable(decl))
    }

    /// The handler of spine action `id`: the home's own, or the running
    /// worker's while it lives.
    fn handler(&self, core: &Core, id: u64) -> Option<Handler> {
        if let Some((_, handler)) = self.handlers.get(&id) {
            return Some(handler.clone());
        }
        let worker = core.worker_schedules.lock().ok()?.upgrade()?;
        worker.handlers.get(&id).map(|(_, handler)| handler.clone())
    }
}

/// The front-door refusal a schedule handler raised in one tick: it
/// travels back up that tick's own call, so no other tick sees it.
type Fault = RefCell<Option<Error>>;

/// The spine's form of `error`, raised by schedule action `id`'s handler.
/// A row the definer may no longer see and an authorization refusal are
/// the spine's own refusals of the definer's rights, which refuse that
/// occurrence terminally while the branch's other schedules fire; any
/// other front-door refusal is kept in `fault` for the tick to answer.
fn schedule_fault(fault: &Fault, id: u64, error: Error) -> worth_relational::Error {
    if let Some(fatal) = error.fatal_schedule_cause() {
        *fault.borrow_mut() = Some(error);
        return fatal;
    }
    if let Error::Relational(error) = error {
        return *error;
    }
    if let Error::NotFound(entity) = error {
        return worth_relational::Error::UnknownEntity(entity);
    }
    if let Error::Authz(refusal) = error {
        return worth_relational::Error::Authz(*refusal);
    }
    *fault.borrow_mut() = Some(error);
    worth_relational::Error::UnknownAction(id)
}

/// The tick's answer for `error`: the handler's own refusal when it raised
/// one, else the spine's.
fn take_fault(fault: &Fault, error: worth_relational::Error) -> Error {
    fault.borrow_mut().take().unwrap_or_else(|| error.into())
}

/// One tick of a branch's schedules, which no other tick of that branch
/// overlaps while it runs.
struct Ticking<'a> {
    core: &'a Core,
    branch: BranchId,
}

impl Drop for Ticking<'_> {
    fn drop(&mut self) {
        let mut ticking = self.core.ticking.lock().unwrap_or_else(|p| p.into_inner());
        ticking.remove(&self.branch);
    }
}

impl Core {
    /// Claims `branch` for one tick, refused while another tick of it runs:
    /// a publication wake can re-enter a tick, and a firing in flight must
    /// not fire again.
    fn begin_tick(&self, branch: BranchId) -> Result<Ticking<'_>, Error> {
        if !self.ticking.lock()?.insert(branch) {
            return Err(Error::Contended { attempts: 1 });
        }
        Ok(Ticking { core: self, branch })
    }

    fn report_schedule(
        tick: &mut ScheduleTick<'_, Error>,
        (fault, first): (&Fault, &mut Option<Error>),
        id: EntityId,
        error: worth_relational::Error,
    ) {
        if error.is_fatal() {
            // A fatal error also ends the tick. Keep the original for its caller.
            if let Some(on_error) = &mut tick.on_error {
                let kept = fault.borrow().clone();
                on_error(id, kept.unwrap_or_else(|| error.into()));
            }
            return;
        }
        let cause = take_fault(fault, error);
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
    #[inline]
    pub fn schedule_posture(&self) -> Result<SchedulePosture, Error> {
        self.core.require_open()?;
        Ok(self.core.rel.schedule_posture()?)
    }

    /// Changes timer admission durably without enabling any provider.
    #[inline]
    pub fn set_schedule_posture(&self, posture: SchedulePosture) -> Result<Receipt, Error>
    where
        P: worth_query_decl::WorthProgram,
    {
        self.core.require_open()?;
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
    #[inline]
    pub fn tick_schedules<'a>(
        &self,
        tick: impl Into<ScheduleTick<'a, Error>>,
    ) -> Result<Vec<Fired>, Error>
    where
        P: worth_query_decl::WorthProgram,
    {
        self.schedules.tick(&self.core, tick.into())
    }

    /// A new schedule needs an immediate tick to persist its origin.
    /// Otherwise return the first outstanding occurrence on `branch`.
    #[inline]
    pub fn next_wake(&self, branch: BranchId) -> Result<Option<Tick>, Error> {
        self.core.require_open()?;
        Ok(self.core.rel.next_wake(branch)?)
    }
}

impl ScheduleRegistry {
    fn tick(
        &self,
        core: &Arc<Core>,
        mut tick: ScheduleTick<'_, Error>,
    ) -> Result<Vec<Fired>, Error> {
        core.require_open()?;

        let _ticking = core.begin_tick(tick.branch)?;
        let (fault, mut first) = (Fault::default(), None);
        let run = |id, tx: &mut Tx, occurrence: &Occurrence| {
            self.run_schedule(core, &fault, id, tx, occurrence)
        };
        let branch = tick.branch;
        let mut report =
            |id, error| Core::report_schedule(&mut tick, (&fault, &mut first), id, error);
        let fired = (core.rel)
            .fire_due(Firing {
                tick: ScheduleTick {
                    branch,
                    on_error: Some(&mut report),
                },
                run: Some(&run),
            })
            .map_err(|error| take_fault(&fault, error))?;
        if fired.is_empty()
            && let Some(error) = first
        {
            return Err(error);
        }
        Ok(fired)
    }

    /// Runs schedule action `id`'s handler; what it raises stays in `fault`,
    /// on this call's stack, and the spine sees only its cause.
    fn run_schedule(
        &self,
        core: &Arc<Core>,
        fault: &Fault,
        id: u64,
        tx: &mut Tx,
        occurrence: &Occurrence,
    ) -> Result<(), worth_relational::Error> {
        let handler = (self.handler(core, id)).ok_or(worth_relational::Error::UnknownAction(id))?;
        let run = || handler(core, tx, occurrence);
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(run))
            .unwrap_or_else(|_| Err(worth_exec::Error::WorkerPanicked { index: 0 }.into()))
            .map_err(|error| schedule_fault(fault, id, error))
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
        matches!(
            self,
            Self::Store(e) if matches!(**e, worth_store::Error::Crashed | worth_store::Error::Poisoned)
        ) || matches!(self, Self::Relational(e) if e.is_fatal())
            || matches!(
                self,
                Self::ScheduleFailures(failures) if failures.iter().any(|(_, cause)| cause.is_fatal())
            )
    }
}
