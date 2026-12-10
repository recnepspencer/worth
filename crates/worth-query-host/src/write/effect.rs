//! External effects and schedules an action commits with its writes: an
//! effect becomes a pending row of the home effect ledger in the action's
//! own commit, and a schedule's definition lands with it, firing as the
//! principal that defined it.

use worth_id::{derive, Domain, EntityId, TableId};
use worth_query_decl::{ActionDecl, Declares, WorthAction};
use worth_relational::{EffectIntent, ScheduleSpec};
use worth_signal::Temporal;

use super::Draft;
use crate::schema::{digest_u64, name_id};
use crate::Error;

impl<P, A> Draft<'_, P, A> {
    /// Sends `intent` once this action commits: it becomes a pending row
    /// of the home effect ledger in the same commit, dispatched only after
    /// that commit is durable. Refused unless the action's effect posture
    /// is external.
    pub fn send_effect(&mut self, intent: EffectIntent) -> Result<(), Error> {
        if !self.log.effects_admitted {
            return Err(Error::UndeclaredEffect);
        }
        self.tx.enqueue_effect(intent);
        Ok(())
    }

    /// Defines schedule `name` on this branch, firing action `S`'s
    /// registered handler when `temporal` says, as the principal writing
    /// this action, whom the spine binds to the definition on its branch.
    /// Redefining a name replaces its schedule.
    pub fn schedule<S: WorthAction>(
        &mut self,
        name: &[u8],
        temporal: Temporal,
    ) -> Result<EntityId, Error>
    where
        P: Declares<S>,
    {
        let schedule = schedule_id(name);
        let spec = ScheduleSpec::new(schedule, temporal, action_id(&S::ACTION));
        self.tx.define_schedule(spec)?;
        Ok(schedule)
    }

    /// Removes schedule `name` from this branch.
    pub fn unschedule(&mut self, name: &[u8]) -> Result<(), Error> {
        Ok(self.tx.remove_schedule(schedule_id(name))?)
    }
}

/// The schedule `name` names.
pub(crate) fn schedule_id(name: &[u8]) -> EntityId {
    let digest = derive(Domain::Action, &[b"worth.host.schedule.name", name]);
    let table = TableId::new(name_id("table", "worth.host.schedule.name"));
    EntityId::new(table, digest_u64(&digest) >> 1, 0)
}

/// The spine's action id of declared action `decl`.
pub(crate) fn action_id(decl: &ActionDecl) -> u64 {
    digest_u64(&derive(
        Domain::Action,
        &[b"worth.host.schedule.action", decl.name().as_bytes()],
    ))
}
