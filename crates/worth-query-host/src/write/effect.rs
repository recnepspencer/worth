//! External effects and schedules an action commits with its writes: an
//! effect becomes a pending row of the home effect ledger in the action's
//! own commit, and a schedule's definition lands with it, firing as the
//! principal that defined it.

use worth_id::{Derivation, Domain, EntityId, SystemTable};
use worth_query_decl::lowering::ActionDecl;
use worth_query_decl::lowering::{Action, Declares, WorthAction};
use worth_relational::{EffectIntent, ScheduleSpec};
use worth_signal::Temporal;

use super::Draft;

use crate::Error;

impl<P: worth_query_decl::WorthProgram, A> Draft<'_, P, A> {
    /// Sends `intent` once this action commits: it becomes a pending row
    /// of the home effect ledger in the same commit, dispatched only after
    /// that commit is durable. Refused unless the action's effect posture
    /// is external.
    #[inline]
    pub fn send_effect(&mut self, intent: EffectIntent) -> Result<(), Error> {
        self.inner.send_effect(intent)
    }

    /// Defines schedule `name` on this branch, firing action `S`'s
    /// registered handler when `temporal` says, as the principal writing
    /// this action, whom the spine binds to the definition on its branch.
    /// Redefining a name replaces its schedule. Refused for an action that
    /// requires an ability or a step-up.
    #[inline]
    pub fn schedule<S: WorthAction<Basis = worth_query_decl::lowering::Latest>>(
        &mut self,
        name: &[u8],
        temporal: Temporal,
    ) -> Result<EntityId, Error>
    where
        P: Declares<Action, S>,
    {
        self.inner.schedule::<S>(name, temporal)
    }

    /// Removes schedule `name` from this branch.
    #[inline]
    pub fn unschedule(&mut self, name: &[u8]) -> Result<(), Error> {
        self.inner.unschedule(name)
    }
}

impl crate::write::DraftCore<'_> {
    pub(crate) fn send_effect(&mut self, intent: EffectIntent) -> Result<(), Error> {
        if !self.log.effects_admitted {
            return Err(Error::UndeclaredEffect);
        }
        if intent.max_sends == Some(0) {
            return Err(worth_relational::Error::Schema("invalid effect send limit").into());
        }
        self.tx.enqueue_effect(intent);
        Ok(())
    }

    pub(super) fn schedule<S: WorthAction>(
        &mut self,
        name: &[u8],
        temporal: Temporal,
    ) -> Result<EntityId, Error> {
        schedulable(&S::ACTION)?;
        let schedule = schedule_id(name);
        let spec = ScheduleSpec::new(schedule, temporal, action_id(&S::ACTION));
        self.tx.define_schedule(spec)?;
        Ok(schedule)
    }

    pub(super) fn unschedule(&mut self, name: &[u8]) -> Result<(), Error> {
        Ok(self.tx.remove_schedule(schedule_id(name))?)
    }
}

impl<P: worth_query_decl::WorthProgram> crate::home::GovernanceTx<'_, P> {
    /// Defines or redefines schedule `name` for action `S` bound to `actor`.
    pub fn schedule_as<S: WorthAction<Basis = worth_query_decl::lowering::Latest>>(
        &mut self,
        actor: worth_query_decl::EntityId,
        name: &[u8],
        temporal: Temporal,
    ) -> Result<EntityId, Error>
    where
        P: Declares<Action, S>,
    {
        schedulable(&S::ACTION)?;
        let schedule = schedule_id(name);
        self.tx.define_schedule_as(
            ScheduleSpec::new(schedule, temporal, action_id(&S::ACTION)),
            Some(actor),
        )?;
        Ok(schedule)
    }
}

/// Refuses scheduling `decl` when it requires an ability on its subject or
/// a step-up: a firing has no subject and no proof, so it could decide
/// neither, and running it anyway would skip both.
pub(crate) fn schedulable(decl: &ActionDecl) -> Result<(), Error> {
    if decl.required_ability().is_some()
        || decl.fresh_auth_policy().is_some()
        || decl.approval_rule().is_some()
    {
        return Err(Error::unsupported(
            decl.name(),
            "a schedule has no subject, step-up proof or approval plan for a protected action",
        ));
    }
    Ok(())
}

/// The schedule `name` names.
pub(crate) fn schedule_id(name: &[u8]) -> EntityId {
    let slot = Derivation::new(Domain::Action)
        .framed(b"worth.host.schedule.name")
        .framed(name)
        .slot();
    let table = SystemTable::HostSchedules.table();
    EntityId::new(table, slot, 0)
}

/// The spine's action id of declared action `decl`.
pub(crate) fn action_id(decl: &ActionDecl) -> u64 {
    Derivation::new(Domain::Action)
        .framed(b"worth.host.schedule.action")
        .framed(decl.name().as_bytes())
        .word()
}
