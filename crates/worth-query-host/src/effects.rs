//! The home effect ledger at the front door: effects a batch sent land as
//! pending rows in that batch's own commit, and a driver claims each due
//! one, sends it under its stable idempotency key, and records how it
//! ended. The ledger is the home's own state, for the trusted driver of
//! the home rather than a principal.

use std::collections::BTreeMap;
use std::sync::Arc;
use worth_home::EffectPin;
use worth_home::{Dispatch, DriveReport, EffectDriver, Occurrence, Probe, Receipt};
use worth_query_decl::{Action, Declares, Effect, WorthAction, WorthBinaryValue};
use worth_relational::{
    DriverOutcome, EffectIntent, EffectPayload, EffectPosture, EffectRecord, Inbound,
    ReconcileOutcome,
};

use worth_value::{decode_admitted, encode_column, DecodeBudget, InlineBytes, TypeFingerprint};

use crate::home::{Core, Home, HomeWorker, RunningHomeWorker, ScheduleRegistry};
use crate::{Draft, Error};

/// An inline provider message. Declare the payload with `WorthBinaryValue`
/// and list it in the `effects` of the program that sends it.
/// Include an operation-specific identifier in the payload when identical
/// messages must have distinct idempotency keys.
// v2-guard: law-trait
pub trait WorthEffect: WorthBinaryValue + 'static {
    const DESTINATION: u64;
    const OPERATION: u64;
}

impl<P, A> Draft<'_, P, A> {
    /// Send a typed message with fields resolved by this draft.
    #[inline]
    pub fn send_with_inputs<E: WorthEffect>(
        &mut self,
        message: &E,
        max_sends: u32,
        inputs: Vec<crate::EffectInput>,
    ) -> Result<(), Error>
    where
        P: Declares<Effect, E>,
    {
        self.inner.send_with_inputs::<E>(message, max_sends, inputs)
    }

    /// Enqueue a typed inline message through the ordinary effect fence.
    #[inline]
    pub fn send<E: WorthEffect>(&mut self, message: &E) -> Result<(), Error>
    where
        P: Declares<Effect, E>,
    {
        self.inner.send::<E>(message)
    }

    /// Enqueue a typed inline message with an explicit per-effect send cap.
    #[inline]
    pub fn send_with_limit<E: WorthEffect>(
        &mut self,
        message: &E,
        max_sends: u32,
    ) -> Result<(), Error>
    where
        P: Declares<Effect, E>,
    {
        self.inner.send_with_limit::<E>(message, max_sends)
    }
}

impl crate::write::DraftCore<'_> {
    fn send_with_inputs<E: WorthEffect>(
        &mut self,
        message: &E,
        max_sends: u32,
        inputs: Vec<crate::EffectInput>,
    ) -> Result<(), Error> {
        self.send_bounded(message, Some(max_sends), inputs)
    }

    fn send<E: WorthEffect>(&mut self, message: &E) -> Result<(), Error> {
        self.send_bounded(message, None, Vec::new())
    }

    fn send_with_limit<E: WorthEffect>(
        &mut self,
        message: &E,
        max_sends: u32,
    ) -> Result<(), Error> {
        self.send_bounded(message, Some(max_sends), Vec::new())
    }

    fn send_bounded<E: WorthEffect>(
        &mut self,
        message: &E,
        max_sends: Option<u32>,
        inputs: Vec<crate::EffectInput>,
    ) -> Result<(), Error> {
        let bytes = InlineBytes::try_new(encode_column(message)?.into_vec())?;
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

impl<P: worth_query_decl::WorthProgram> crate::GovernanceTx<'_, P> {
    /// Release a cancelled or refused operation's input custody.
    pub fn release_effect_inputs(&mut self, id: u64) -> Result<(), Error> {
        Ok(self.tx.release_effect_inputs(id)?)
    }

    /// Enqueues typed effect `message` atomically with this governance commit.
    pub fn send_effect<E: WorthEffect>(&mut self, message: &E) -> Result<(), Error>
    where
        P: Declares<Effect, E>,
    {
        let bytes = InlineBytes::try_new(encode_column(message)?.into_vec())?;
        self.tx.enqueue_effect(EffectIntent {
            destination: E::DESTINATION,
            operation: E::OPERATION,
            payload: EffectPayload::Inline(bytes),
            max_sends: None,
        });
        Ok(())
    }
}

type SendHandler = dyn Fn(&Dispatch<'_>, &[u8]) -> Result<DriverOutcome, Error> + Send + Sync;
type ProbeHandler = dyn Fn(&Probe<'_>, &[u8]) -> Result<ReconcileOutcome, Error> + Send + Sync;

struct Route {
    layout: TypeFingerprint,
    send: Option<Box<SendHandler>>,
    probe: Option<Box<ProbeHandler>>,
}

struct Router<'a> {
    routes: BTreeMap<(u64, u64), Route>,
    fallback: Option<&'a dyn EffectDriver>,
    on_error: Arc<dyn Fn(&Error) + Send + Sync>,
}

impl Router<'_> {
    fn inline<'i>(&self, intent: &'i EffectIntent) -> Option<(&Route, &'i [u8])> {
        let (EffectPayload::Inline(bytes) | EffectPayload::WithInputs(bytes, _)) = &intent.payload
        else {
            return None;
        };
        let route = self.routes.get(&(intent.destination, intent.operation))?;
        Some((route, bytes.as_bytes()))
    }
}

impl EffectDriver for Router<'_> {
    fn dispatch(&self, send: &Dispatch<'_>, intent: &EffectIntent) -> DriverOutcome {
        let result = match self.inline(intent) {
            Some((route, bytes)) if let Some(handler) = &route.send => handler(send, bytes),
            None if let Some(driver) = self.fallback => return driver.dispatch(send, intent),
            _ => Err(Error::unsupported(
                "effect",
                "no dispatch handler for this intent",
            )),
        };
        result.unwrap_or_else(|error| {
            (self.on_error)(&error);
            DriverOutcome::Uncertain
        })
    }

    fn reconcile(&self, probe: &Probe<'_>) -> ReconcileOutcome {
        let result = match self.inline(probe.intent()) {
            Some((route, bytes)) if let Some(handler) = &route.probe => handler(probe, bytes),
            None if let Some(driver) = self.fallback => return driver.reconcile(probe),
            _ => Err(Error::unsupported(
                "effect",
                "no reconciliation handler for this intent",
            )),
        };
        result.unwrap_or_else(|error| {
            (self.on_error)(&error);
            ReconcileOutcome::StillUncertain
        })
    }
}

/// Typed provider routes and schedule handlers for one local driver.
#[must_use]
pub struct HomeWorkerBuilder<'a, P> {
    home: Home<P>,
    schedules: ScheduleRegistry,
    router: Router<'a>,
    collision: bool,
}

impl<P: worth_query_decl::WorthProgram> Home<P> {
    /// Configure a manual or single-threaded driver on this open Home.
    #[inline]
    pub fn worker<'a>(&self) -> HomeWorkerBuilder<'a, P> {
        HomeWorkerBuilder {
            home: self.clone(),
            schedules: ScheduleRegistry::default(),
            router: Router {
                routes: BTreeMap::new(),
                fallback: None,
                on_error: Arc::new(|error| {
                    use std::io::Write;
                    let _result = writeln!(std::io::stderr(), "Home worker failed: {error}");
                }),
            },
            collision: false,
        }
    }
}

impl<'a, P: worth_query_decl::WorthProgram> HomeWorkerBuilder<'a, P> {
    fn route<E: WorthEffect>(&mut self) -> &mut Route {
        let route = self
            .router
            .routes
            .entry((E::DESTINATION, E::OPERATION))
            .or_insert(Route {
                layout: E::FINGERPRINT,
                send: None,
                probe: None,
            });
        self.collision |= route.layout != E::FINGERPRINT;
        route
    }

    /// Decode the committed inline payload before releasing a send.
    /// An `Err` is forwarded to [`Self::on_error`] and recorded `Uncertain`.
    pub fn on_effect<E: WorthEffect>(
        mut self,
        handler: impl Fn(&Dispatch<'_>, &E) -> Result<DriverOutcome, Error> + Send + Sync + 'static,
    ) -> Self
    where
        P: Declares<Effect, E>,
    {
        let old = self.route::<E>().send.replace(Box::new(move |send, bytes| {
            let message = decode_admitted(bytes, DecodeBudget::STORED)?;
            handler(send, &message)
        }));
        self.collision |= old.is_some();
        self
    }

    /// Decode the original message for a status question. Only proof of
    /// closure through the probe generation permits a resend.
    /// An `Err` is forwarded to [`Self::on_error`] and recorded `StillUncertain`.
    pub fn on_reconcile<E: WorthEffect>(
        mut self,
        handler: impl Fn(&Probe<'_>, &E) -> Result<ReconcileOutcome, Error> + Send + Sync + 'static,
    ) -> Self
    where
        P: Declares<Effect, E>,
    {
        let old = self
            .route::<E>()
            .probe
            .replace(Box::new(move |probe, bytes| {
                let message = decode_admitted(bytes, DecodeBudget::STORED)?;
                handler(probe, &message)
            }));
        self.collision |= old.is_some();
        self
    }

    /// Use the raw driver for blobs and unregistered routes. Registering
    /// either typed handler reserves both operations for inline messages.
    /// Missing handlers and malformed payloads fail closed.
    pub fn fallback(mut self, driver: &'a dyn EffectDriver) -> Self {
        self.router.fallback = Some(driver);
        self
    }

    /// Register an action through the same admission as HomeBuilder.
    pub fn on_schedule<A: WorthAction>(
        mut self,
        handler: impl Fn(&mut Draft<'_, P, A>, &Occurrence) -> Result<(), Error> + Send + Sync + 'static,
    ) -> Self
    where
        P: Declares<Action, A>,
    {
        let prior = self.schedules.handlers.len();
        self.schedules.register::<P, A>(handler);
        self.collision |= self.schedules.handlers.len() == prior;
        self
    }

    pub fn on_error(mut self, handler: impl Fn(&Error) + Send + Sync + 'static) -> Self {
        self.router.on_error = Arc::new(handler);
        self
    }

    /// Subscribe before the first sample. No thread is started.
    pub fn build(self) -> Result<HomeWorker<'a, P>, Error> {
        if self.collision {
            return Err(Error::unsupported(
                "worker",
                "duplicate handler or conflicting effect layout",
            ));
        }
        let on_error = self.router.on_error.clone();
        let driver: Option<Arc<dyn EffectDriver + 'a>> =
            if self.router.routes.is_empty() && self.router.fallback.is_none() {
                None
            } else {
                Some(Arc::new(self.router))
            };
        HomeWorker::new(self.home, self.schedules, driver, on_error)
    }
}

impl<P: worth_query_decl::WorthProgram> HomeWorkerBuilder<'static, P> {
    /// Start one joinable thread. Provider calls must use bounded I/O.
    pub fn spawn(self) -> Result<RunningHomeWorker, Error> {
        self.build()?.start()
    }
}

/// The home effect ledger.
pub struct HomeEffectLedger<'h> {
    core: &'h Core,
}

impl<P: worth_query_decl::WorthProgram> Home<P> {
    /// The home effect ledger, for the home's trusted effect driver.
    #[inline]
    pub fn effects(&self) -> HomeEffectLedger<'_> {
        HomeEffectLedger { core: &self.core }
    }
}

impl HomeEffectLedger<'_> {
    /// Sends pending effects under durable claims and reconciles uncertain
    /// and orphaned claims by key, at most `limit` total per pass.
    pub fn drive_effects(
        &self,
        driver: &dyn EffectDriver,
        limit: usize,
    ) -> Result<DriveReport, Error> {
        self.core.require_open()?;
        Ok(self.core.rel.drive_effects(driver, limit)?)
    }

    /// Up to `limit` pending effects this home may dispatch, in lane order.
    pub fn due_effects(&self, limit: usize) -> Result<Vec<EffectRecord>, Error> {
        self.core.require_open()?;
        Ok(self.core.rel.due_effects(limit)?)
    }

    /// Effect `id` as the ledger records it.
    pub fn effect(&self, id: u64) -> Result<EffectRecord, Error> {
        self.core.require_open()?;
        Ok(self.core.rel.effect(id)?)
    }

    /// Earliest authority-clock deadline across enabled lanes.
    pub fn next_due(&self) -> Result<Option<crate::Timestamp>, Error> {
        self.core.require_open()?;
        Ok(self.core.rel.next_due()?)
    }
    pub fn dead_letters(&self, after: Option<u64>, limit: u16) -> Result<Vec<EffectRecord>, Error> {
        self.core.require_open()?;
        Ok(self.core.rel.dead_letters(after, limit)?)
    }
    pub fn resume_probe(&self, id: u64, expected_generation: u64) -> Result<Receipt, Error> {
        self.core.require_open()?;
        Ok(self.core.rel.resume_probe(id, expected_generation)?)
    }
    /// Correlate a completion only. A lookup pin accepts only Confirmed.
    /// Capture Dispatch::pin or Probe::pin before I/O for negative evidence.
    pub fn effect_pin(&self, id: u64, key: &crate::IdempotencyKey) -> Result<EffectPin, Error> {
        self.core.require_open()?;
        Ok(self.core.rel.effect_pin(id, key)?)
    }

    /// Authenticate the provider reply before submitting the pin
    /// captured from Dispatch or Probe before I/O.
    pub fn report(
        &self,
        pin: EffectPin,
        outcome: ReconcileOutcome,
    ) -> Result<Inbound<Receipt>, Error> {
        Ok(self.core.rel.report(pin, outcome)?)
    }

    /// Confirms an unsettled effect directly by id and idempotency key from
    /// an authenticated out-of-band reply or completion commit.
    pub fn confirm_effect(
        &self,
        id: u64,
        key: &crate::IdempotencyKey,
    ) -> Result<Inbound<Receipt>, Error> {
        self.core.require_open()?;
        Ok(self.core.rel.confirm_effect(id, key)?)
    }

    /// Which effects this home may dispatch: live unless set otherwise.
    /// An environment fork starts inert.
    pub fn effect_posture(&self) -> Result<EffectPosture, Error> {
        self.core.require_open()?;
        Ok(self.core.rel.effect_posture()?)
    }

    /// Sets which effects this home may dispatch, durably: opting a fork in
    /// to dispatch, or holding the home's effects back. An effect the
    /// posture does not admit is never due.
    pub fn set_effect_posture(&self, posture: EffectPosture) -> Result<Receipt, Error> {
        self.core.require_open()?;
        Ok(self.core.rel.set_effect_posture(posture)?)
    }
}
