//! External effects and schedules an action commits with its writes: an
//! effect becomes a pending row of the home effect ledger in the action's
//! own commit, and a schedule's definition lands with it, firing as the
//! principal that defined it.

use worth_id::EntityId;
use worth_query_decl::lowering::{Action, Declares, Effect, Latest, WorthAction, WorthEffect};
use worth_query_runtime::{action_id, schedulable, schedule_id};
use worth_relational::{EffectInput, EffectIntent, EffectPayload, ScheduleSpec};
use worth_signal::Temporal;
use worth_value::{encode_column, RawBytes};

use super::Draft;

use crate::Error;

impl<P: worth_query_decl::WorthProgram, A> Draft<'_, P, A> {
    /// Defines schedule `name` on this branch, firing action `S`'s
    /// registered handler when `temporal` says, as the principal writing
    /// this action, whom the spine binds to the definition on its branch.
    /// Redefining a name replaces its schedule. Refused for an action that
    /// requires an ability or a step-up.
    #[inline]
    pub(crate) fn schedule_inner<S: WorthAction<Basis = Latest>>(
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
    pub(crate) fn unschedule_inner(&mut self, name: &[u8]) -> Result<(), Error> {
        self.inner.unschedule(name)
    }
}

impl crate::write::DraftCore<'_> {
    pub(crate) fn send_effect(&mut self, intent: EffectIntent) -> Result<(), Error> {
        if !self.log.effects_admitted {
            return Err(worth_query_runtime::error_from_inner(
                worth_query_runtime::ErrorInner::UndeclaredEffect,
            ));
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

impl<P: worth_query_decl::lowering::ProgramScope, A> Draft<'_, P, A> {
    /// Send a typed message with fields resolved by this draft.
    #[inline]
    pub(crate) fn send_with_inputs_inner<E: WorthEffect>(
        &mut self,
        message: &E,
        max_sends: u32,
        inputs: Vec<EffectInput>,
    ) -> Result<(), Error>
    where
        P: Declares<Effect, E>,
    {
        self.inner
            .send_bounded::<E>(message, Some(max_sends), inputs)
    }

    /// Enqueue a typed inline message through the ordinary effect fence.
    #[inline]
    pub fn send<E: WorthEffect>(&mut self, message: &E) -> Result<(), Error>
    where
        P: Declares<Effect, E>,
    {
        self.inner.send_bounded::<E>(message, None, Vec::new())
    }

    /// Enqueue an already-encoded effect whose `(destination, operation)` is
    /// verified against the program's declared effects (for platform crates
    /// like `worth-jobs` whose `AppendWebhook` dispatches a provider's declared
    /// `InboxDelivery<H>`).
    #[inline]
    pub(crate) fn send_declared_effect_inner(
        &mut self,
        destination: u64,
        operation: u64,
        payload: RawBytes,
    ) -> Result<(), Error> {
        let declared = self
            .inner
            .core
            .program
            .parts()
            .effects
            .iter()
            .any(|e| e.lane() == Some((destination, operation)));
        if !declared {
            return Err(worth_query_runtime::error_from_inner(
                worth_query_runtime::ErrorInner::UndeclaredEffect,
            ));
        }
        self.inner.send_effect(EffectIntent {
            destination,
            operation,
            payload: EffectPayload::Inline(payload),
            max_sends: None,
        })
    }
}

impl crate::write::DraftCore<'_> {
    fn send_bounded<E: WorthEffect>(
        &mut self,
        message: &E,
        max_sends: Option<u32>,
        inputs: Vec<EffectInput>,
    ) -> Result<(), Error> {
        let bytes = RawBytes::try_new(encode_column(message)?.into_vec())?;
        self.send_effect(EffectIntent {
            destination: E::DESTINATION,
            operation: E::OPERATION,
            payload: if inputs.is_empty() {
                EffectPayload::Inline(bytes)
            } else {
                EffectPayload::WithInputs(bytes, inputs)
            },
            max_sends,
        })
    }
}
