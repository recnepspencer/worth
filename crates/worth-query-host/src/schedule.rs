//! Schedules: a definition lands with the action that writes it
//! ([`Draft::schedule`](crate::Draft::schedule)); each firing is one
//! atomic commit of the handler the home was built with, run as the
//! principal that defined the schedule, together with the frontier it
//! advances and the effects it sends. Time is the home's clock, so a
//! manual clock drives every firing deterministically; nothing sleeps.

use std::sync::Arc;

use worth_id::BranchId;
use worth_query_decl::WorthAction;
use worth_relational::{Fired, Occurrence, Receipt, SchedulePosture};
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
            write_in(core, tx, Some(&decl), |d| handler(d, occurrence)).map(|_| ())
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
            let handler = handler.clone();
            let home = Arc::downgrade(core);
            core.rel.register_action(id, move |tx, occurrence| {
                let core = home.upgrade().ok_or(worth_relational::Error::HomeClosed)?;
                handler(&core, tx, occurrence).map_err(|error| core.schedule_fault(id, error))
            })?;
        }
        Ok(())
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
        let receipt = self.core.rel.set_schedule_posture(posture)?;
        self.core.due.notify();
        Ok(receipt)
    }

    /// Fires every occurrence of `branch`'s schedules due by the home's
    /// clock now, each as its own commit; a firing whose defining
    /// principal may no longer see a row its handler reads, or write what
    /// it writes, is refused terminally and recorded as such, and the
    /// branch's other schedules still fire.
    pub fn tick_schedules(&self, branch: BranchId) -> Result<Vec<Fired>, Error> {
        self.core.admit(FrontDoorOp::Schedules)?;
        let ticking = self.core.ticking.lock()?;
        self.core.fault.lock()?.take();
        match self.core.rel.fire_due(branch) {
            Ok(fired) => {
                drop(ticking);
                if !fired.is_empty() {
                    self.core.due.notify();
                }
                Ok(fired)
            }
            Err(error) => Err(self
                .core
                .fault
                .lock()?
                .take()
                .unwrap_or_else(|| error.into())),
        }
    }

    /// The earliest tick of the home's clock at which one of `branch`'s
    /// schedules is due, so a driver knows when to tick next.
    pub fn next_wake(&self, branch: BranchId) -> Result<Option<Tick>, Error> {
        self.core.admit(FrontDoorOp::Schedules)?;
        Ok(self.core.rel.next_wake(branch)?)
    }
}

impl Error {
    /// A due occurrence may be retried on the very next driver turn.
    pub fn is_conflict(&self) -> bool {
        matches!(self, Self::Relational(e) if matches!(**e, worth_relational::Error::Conflict(_)))
            || matches!(self, Self::Contended { .. })
    }
    /// The home can no longer serve requests.
    pub fn is_fatal(&self) -> bool {
        use worth_relational::Error as Rel;
        matches!(self, Self::Relational(e) if matches!(**e, Rel::HomeClosed | Rel::Poisoned | Rel::Corrupt(_)))
    }
}
