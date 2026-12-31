//! Schedule posture, ticking, and next-wake queries on `OpsHome`.

use worth_home::{Fired, Receipt, ScheduleTick};
use worth_id::BranchId;
use worth_query_decl::WorthProgram;
use worth_query_host::Error;
use worth_query_runtime::run_schedules;
use worth_relational::SchedulePosture;
use worth_signal::Tick;

use super::OpsHome;

impl<P: worth_query_decl::lowering::ProgramScope> OpsHome<'_, P> {
    /// Whether this home's schedules fire: live unless set otherwise.
    #[inline]
    pub fn schedule_posture(&self) -> Result<SchedulePosture, Error> {
        self.core().require_open()?;
        Ok(self.core().rel.schedule_posture()?)
    }

    /// Sets whether this home's schedules fire, durably.
    #[inline]
    pub fn set_schedule_posture(&self, posture: SchedulePosture) -> Result<Receipt, Error>
    where
        P: WorthProgram,
    {
        self.core().require_open()?;
        Ok(self.core().rel.set_schedule_posture(posture)?)
    }

    /// Fires every occurrence of `branch`'s schedules due by the home's clock now.
    #[inline]
    pub fn tick_schedules<'a>(
        &self,
        tick: impl Into<ScheduleTick<'a, Error>>,
    ) -> Result<Vec<Fired>, Error>
    where
        P: WorthProgram,
    {
        run_schedules(self.core(), self.schedules(), tick.into())
    }

    /// A new schedule needs an immediate tick to persist its origin.
    /// Otherwise return the first outstanding occurrence on `branch`.
    #[inline]
    pub fn next_wake(&self, branch: BranchId) -> Result<Option<Tick>, Error> {
        self.core().require_open()?;
        Ok(self.core().rel.next_wake(branch)?)
    }
}
