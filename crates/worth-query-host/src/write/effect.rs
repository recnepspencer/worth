//! External effects and schedules a batch commits with its writes: an
//! effect becomes a pending row of the home effect ledger in the batch's
//! own commit, and a schedule's definition lands with it, firing as the
//! principal that defined it.

use worth_id::{derive, Domain, EntityId, TableId};
use worth_query_decl::{ActionDecl, Declares, EffectPosture, WorthAction};
use worth_relational::{EffectIntent, ScheduleSpec, Tx};
use worth_signal::Temporal;
use worth_value::Value;

use super::Write;
use crate::home::{corrupt, put_in, HostRecord};
use crate::schema::{digest_u64, name_id};
use crate::Error;

impl<P> Write<'_, P> {
    /// Sends `intent` once this batch commits: it becomes a pending row of
    /// the home effect ledger in the same commit, dispatched only after
    /// that commit is durable. Refused unless the batch runs a declared
    /// action whose effect posture is external.
    pub fn send_effect(&mut self, intent: EffectIntent) -> Result<(), Error> {
        if !self.log.effects_admitted {
            return Err(Error::UndeclaredEffect);
        }
        self.tx.enqueue_effect(intent);
        self.log.effects += 1;
        Ok(())
    }

    /// Defines schedule `name` on this branch, firing action `A`'s
    /// registered handler when `temporal` says, as the principal writing
    /// this batch. Redefining a name replaces its schedule.
    pub fn schedule<A: WorthAction>(
        &mut self,
        name: &[u8],
        temporal: Temporal,
    ) -> Result<EntityId, Error>
    where
        P: Declares<A>,
    {
        let schedule = schedule_id(name);
        let spec = ScheduleSpec::new(schedule, temporal, action_id(&A::ACTION));
        self.tx.define_schedule(spec)?;
        let definer = self.view.audience().principal();
        put_in(self.tx, &ScheduleOwner { schedule, definer })?;
        Ok(schedule)
    }

    /// Removes schedule `name` from this branch.
    pub fn unschedule(&mut self, name: &[u8]) -> Result<(), Error> {
        Ok(self.tx.remove_schedule(schedule_id(name))?)
    }

    /// Admits the effects of `action`, the declared action the batch runs.
    pub(crate) fn admit_effects(&mut self, action: Option<&ActionDecl>) {
        self.log.effects_admitted =
            action.is_some_and(|decl| decl.effect() == EffectPosture::ExternalEffect);
    }
}

/// The schedule `name` names.
pub(crate) fn schedule_id(name: &[u8]) -> EntityId {
    let digest = derive(Domain::Action, &[b"worth.host.schedule", name]);
    let table = TableId::new(name_id("table", "worth.host.schedule"));
    EntityId::new(table, digest_u64(&digest) >> 1, 0)
}

/// The spine's action id of declared action `decl`.
pub(crate) fn action_id(decl: &ActionDecl) -> u64 {
    digest_u64(&derive(
        Domain::Action,
        &[b"worth.host.schedule.action", decl.name().as_bytes()],
    ))
}

/// Who defined a schedule: its firings run as them.
pub(crate) struct ScheduleOwner {
    pub(crate) schedule: EntityId,
    pub(crate) definer: EntityId,
}

impl HostRecord for ScheduleOwner {
    const SPACE: &'static str = "worth.host.schedule";
    const INDEXED: bool = false;

    fn key(&self) -> Vec<u8> {
        self.schedule.to_le_bytes().to_vec()
    }

    fn fields(&self) -> Vec<Value> {
        vec![Value::Entity(self.definer)]
    }

    fn decode(key: &[u8], fields: &[Value]) -> Result<Self, Error> {
        let refuse = || corrupt("host schedule owner record");
        let [Value::Entity(definer)] = fields else {
            return Err(refuse());
        };
        let key: [u8; EntityId::WIRE_BYTES] = key.try_into().map_err(|_| refuse())?;
        Ok(Self {
            schedule: EntityId::from_le_bytes(key),
            definer: *definer,
        })
    }
}

/// The principal schedule `schedule` fires as, read through `tx`.
pub(crate) fn definer(tx: &mut Tx, schedule: EntityId) -> Result<EntityId, Error> {
    let owner: Option<ScheduleOwner> = crate::home::get_in(tx, &schedule.to_le_bytes())?;
    owner
        .map(|owner| owner.definer)
        .ok_or_else(|| corrupt("schedule without an owner"))
}
