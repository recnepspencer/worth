//! Schedules: a definition lands with the batch that writes it
//! ([`Write::schedule`](crate::Write::schedule)); each firing is one
//! atomic commit of the handler the home was built with, run as the
//! principal that defined the schedule, together with the frontier it
//! advances and the effects it sends. Time is the home's clock, so a
//! manual clock drives every firing deterministically; nothing sleeps.

use std::collections::BTreeMap;
use std::sync::Arc;

use worth_id::BranchId;
use worth_query_decl::WorthAction;
use worth_relational::{Fired, Occurrence, Tx};
use worth_signal::Tick;

use crate::home::corrupt;
use crate::home::{Core, Home};
use crate::lifecycle::FrontDoorOp;
use crate::write::{action_id, confine, write_in, Write};
use crate::Error;

/// A schedule handler, its program erased.
type Handler = Arc<dyn Fn(&Core, &mut Tx, &Occurrence) -> Result<(), Error> + Send + Sync>;

/// The schedule handlers a home is opened with, by spine action id.
#[derive(Default)]
pub(crate) struct ScheduleRegistry {
    handlers: BTreeMap<u64, Handler>,
}

impl ScheduleRegistry {
    /// Registers `handler` as what every schedule of action `A` does when
    /// it fires: writes as the defining principal, confined to the rows
    /// `A` declares, sending effects only when `A`'s posture is external.
    pub(crate) fn register<P: 'static, A: WorthAction>(
        &mut self,
        handler: impl Fn(&mut Write<'_, P>, &Occurrence) -> Result<(), Error> + Send + Sync + 'static,
    ) {
        let decl = A::ACTION;
        let run: Handler = Arc::new(move |core, tx, occurrence| {
            let branch = tx.branch();
            // The spine binds the principal that defined this schedule on
            // this branch before the handler runs.
            let definer = tx
                .actor()
                .ok_or_else(|| corrupt("schedule without a definer"))?;
            let parent = tx.base_head();
            let at = (branch, definer, parent);
            write_in::<P, ()>(core, tx, at, |w| {
                w.admit_effects(Some(&decl));
                handler(w, occurrence)?;
                confine(&decl, w)
            })
            .map(|_| ())
        });
        self.handlers.insert(action_id(&decl), run);
    }

    /// Gives the spine every handler, each reaching the home weakly so the
    /// home's own registry never keeps it open.
    pub(crate) fn install(self, core: &Arc<Core>) -> Result<(), Error> {
        for (id, handler) in self.handlers {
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
    /// Fires every occurrence of `branch`'s schedules due by the home's
    /// clock now, each as its own commit; a firing whose defining
    /// principal may no longer see a row its handler reads, or write what
    /// it writes, is refused terminally and recorded as such, and the
    /// branch's other schedules still fire.
    pub fn tick_schedules(&self, branch: BranchId) -> Result<Vec<Fired>, Error> {
        self.core.admit(FrontDoorOp::Schedules)?;
        let _ticking = self.core.ticking.lock()?;
        self.core.fault.lock()?.take();
        match self.core.rel.fire_due(branch) {
            Ok(fired) => Ok(fired),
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
