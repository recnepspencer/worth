//! Typed effect routing and schedule registration for one local home worker.

use std::collections::BTreeMap;
use std::sync::Arc;

use worth_home::{Dispatch, EffectDriver, Probe};
use worth_query_decl::lowering::{Action, Declares, Effect, ProgramScope, WorthEffect};
use worth_query_decl::WorthProgram;
use worth_query_host::{Error, Home, ScheduledAction};
use worth_query_runtime::{RuntimeHome, ScheduleRegistry};
use worth_relational::{DriverOutcome, EffectIntent, EffectPayload, ReconcileOutcome};
use worth_value::{decode_admitted, DecodeBudget, TypeFingerprint};

use crate::ops_home::OpsHome;
use crate::worker::{HomeWorker, RunningHomeWorker};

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
pub struct HomeWorkerBuilder<'a, P: ProgramScope> {
    home: Home<P>,
    schedules: ScheduleRegistry,
    router: Router<'a>,
    collision: bool,
}

impl<'a, P: WorthProgram> OpsHome<'_, P> {
    /// Configure a manual or single-threaded driver on this open Home.
    #[inline]
    pub fn worker(&self) -> HomeWorkerBuilder<'a, P> {
        HomeWorkerBuilder::new(self.home)
    }
}

impl<'a, P: WorthProgram> HomeWorkerBuilder<'a, P> {
    /// Configure a manual or single-threaded driver on this open Home.
    #[inline]
    pub fn new(home: &Home<P>) -> Self {
        HomeWorkerBuilder {
            home: home.clone(),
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

    /// Decode the original message for a status question.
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

    /// Use the raw driver for blobs and unregistered routes.
    pub fn fallback(mut self, driver: &'a dyn EffectDriver) -> Self {
        self.router.fallback = Some(driver);
        self
    }

    /// Register an installed scheduled action through the same admission as `HomeBuilder`.
    pub fn on_schedule<A: ScheduledAction<P>>(mut self) -> Self
    where
        P: Declares<Action, A> + 'static,
    {
        let resources = <Home<P> as RuntimeHome<P>>::runtime_resources(&self.home).clone();
        self.schedules
            .register::<Home<P>, P, A>(resources, A::apply_scheduled);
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

impl<P: WorthProgram> HomeWorkerBuilder<'static, P> {
    /// Start one joinable thread. Provider calls must use bounded I/O.
    pub fn spawn(self) -> Result<RunningHomeWorker, Error> {
        self.build()?.start()
    }
}
