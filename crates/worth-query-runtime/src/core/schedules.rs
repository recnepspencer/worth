//! Schedule registry, Verus-verified RAII schedule registration, and schedule ticking.

use std::cell::RefCell;
use std::collections::btree_map::Entry;
use std::collections::BTreeMap;
use std::sync::Arc;

use worth_home::{Fired, Firing, Occurrence, ScheduleTick};
use worth_id::{BranchId, EntityId};
use worth_query_decl::lowering::ActionDecl;
use worth_query_settle::SettlementBindings;
use worth_relational::Tx;
use worth_value::Timestamp;

use super::{Core, Installed};
use crate::error::{error_from_inner, error_into_inner, fatal_schedule_cause, ErrorInner};
use crate::kernel::{admit_schedule_claim, release_schedule_claim};
use crate::Error;

/// A schedule handler, its program erased.
pub type Handler = Arc<dyn Fn(&Arc<Core>, &mut Tx, &Occurrence) -> Result<(), Error> + Send + Sync>;

/// The schedule handlers a home or worker is opened with, by spine action id.
#[derive(Default)]
// v2-guard: plain-data
pub struct ScheduleRegistry {
    pub handlers: BTreeMap<u64, (ActionDecl, Handler)>,
    pub twice: Option<&'static str>,
}

/// All builder bindings accumulated before opening a home.
#[derive(Default)]
// v2-guard: plain-data
pub struct Bindings {
    pub settlement: SettlementBindings,
    pub schedules: ScheduleRegistry,
    pub installed: Installed,
}

/// Spine action id of a declared action.
pub fn action_id(decl: &ActionDecl) -> u64 {
    worth_id::Derivation::new(worth_id::Domain::Action)
        .framed(b"worth.host.schedule.action")
        .framed(decl.name().as_bytes())
        .word()
}

/// The schedule `name` names.
pub fn schedule_id(name: &[u8]) -> EntityId {
    let slot = worth_id::Derivation::new(worth_id::Domain::Action)
        .framed(b"worth.host.schedule.name")
        .framed(name)
        .slot();
    let table = worth_id::SystemTable::HostSchedules.table();
    EntityId::new(table, slot, 0)
}

/// Refuses scheduling `decl` when it requires an ability on its subject,
/// a step-up, or an approval plan.
pub fn schedulable(decl: &ActionDecl) -> Result<(), Error> {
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

impl ScheduleRegistry {
    /// Insert a schedule handler for `decl`.
    pub fn insert_handler(&mut self, decl: ActionDecl, run: Handler) {
        let Entry::Vacant(slot) = self.handlers.entry(action_id(&decl)) else {
            self.twice.get_or_insert(decl.name());
            return;
        };
        slot.insert((decl, run));
    }

    /// Register a typed installed scheduled action handler via `RuntimeScheduleWrite`.
    pub fn register<H, P, A>(
        &mut self,
        resources: Arc<std::sync::OnceLock<P::Resources>>,
        handler: fn(&mut H::Draft<'_>, &Occurrence, &P::Resources) -> Result<(), Error>,
    ) where
        P: worth_query_decl::lowering::ProgramScope,
        H: super::RuntimeScheduleWrite<P, A> + 'static,
        A: worth_query_decl::lowering::WorthAction<Basis = worth_query_decl::lowering::Latest>,
    {
        let decl = A::ACTION;
        let run: Handler = Arc::new(move |core, tx, occurrence| {
            let res = resources.get().ok_or_else(|| {
                Error::unsupported(decl.name(), "home resources were not initialized")
            })?;
            H::run_scheduled(core, tx, &decl, occurrence, res, handler)
        });
        self.insert_handler(decl, run);
    }

    /// Refuses duplicate handlers and actions no schedule may fire.
    pub fn admit(&self) -> Result<(), Error> {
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
    pub(crate) fn handler(&self, core: &Core, id: u64) -> Option<Handler> {
        if let Some((_, handler)) = self.handlers.get(&id) {
            return Some(handler.clone());
        }
        let worker = core.worker_schedules.lock().ok()?.upgrade()?;
        worker.handlers.get(&id).map(|(_, handler)| handler.clone())
    }
}

/// RAII claim on a home's single worker-schedule slot, linearized under the
/// home's schedule mutex via Verus-verified `admit_schedule_claim` and
/// `release_schedule_claim`. Dropping this handle withdraws only its own claim.
#[must_use]
pub struct ScheduleRegistration {
    core: Arc<Core>,
    handlers: Arc<ScheduleRegistry>,
}

impl ScheduleRegistration {
    /// Admit a complete worker handler set under the same lock used by lookup.
    pub fn register(
        core: Arc<Core>,
        home_schedules: &ScheduleRegistry,
        worker_schedules: ScheduleRegistry,
    ) -> Result<Self, Error> {
        core.require_open()?;
        worker_schedules.admit()?;
        let handlers = Arc::new(worker_schedules);
        if !handlers.handlers.is_empty() {
            let overlaps = handlers
                .handlers
                .keys()
                .any(|id| home_schedules.handlers.contains_key(id));
            let mut slot = core.worker_schedules.lock()?;
            if !admit_schedule_claim(slot.strong_count() != 0, overlaps) {
                return Err(Error::unsupported(
                    "schedule",
                    "schedule handler already registered",
                ));
            }
            *slot = Arc::downgrade(&handlers);
        }
        Ok(Self { core, handlers })
    }

    /// The home's clock now.
    pub fn clock(&self) -> Result<Timestamp, Error> {
        self.core.now()
    }
}

impl Drop for ScheduleRegistration {
    fn drop(&mut self) {
        let mut slot = self
            .core
            .worker_schedules
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if release_schedule_claim(
            !self.handlers.handlers.is_empty(),
            slot.ptr_eq(&Arc::downgrade(&self.handlers)),
        ) {
            *slot = std::sync::Weak::new();
        }
    }
}

type Fault = RefCell<Option<Error>>;

fn schedule_fault(fault: &Fault, id: u64, error: Error) -> worth_relational::Error {
    if let Some(fatal) = fatal_schedule_cause(&error) {
        *fault.borrow_mut() = Some(error);
        return fatal;
    }
    let inner = error_into_inner(error);
    if let ErrorInner::Relational(e) = inner {
        return *e;
    }
    if let ErrorInner::NotFound(entity) = inner {
        return worth_relational::Error::UnknownEntity(entity);
    }
    if let ErrorInner::Authz(refusal) = inner {
        return worth_relational::Error::Authz(*refusal);
    }
    *fault.borrow_mut() = Some(error_from_inner(inner));
    worth_relational::Error::UnknownAction(id)
}

fn take_fault(fault: &Fault, error: worth_relational::Error) -> Error {
    fault.borrow_mut().take().unwrap_or_else(|| error.into())
}

struct Ticking<'a> {
    core: &'a Core,
    branch: BranchId,
}

impl Drop for Ticking<'_> {
    fn drop(&mut self) {
        let mut ticking = self
            .core
            .ticking
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        ticking.remove(&self.branch);
    }
}

fn begin_tick(core: &Core, branch: BranchId) -> Result<Ticking<'_>, Error> {
    if !core.ticking.lock()?.insert(branch) {
        return Err(Error::contended(1));
    }
    Ok(Ticking { core, branch })
}

fn report_schedule(
    tick: &mut ScheduleTick<'_, Error>,
    (fault, first): (&Fault, &mut Option<Error>),
    id: EntityId,
    error: worth_relational::Error,
) {
    if error.is_fatal() {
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

/// Consolidate per-schedule failures reported during a worker turn.
pub fn schedule_result(
    result: Result<Vec<Fired>, Error>,
    failures: Vec<(EntityId, Error)>,
) -> Result<(), Error> {
    if failures.is_empty() {
        result.map(drop)
    } else {
        Err(error_from_inner(ErrorInner::ScheduleFailures(failures)))
    }
}

/// Tick all due schedules on `tick.branch` under `schedules` + active worker registry.
pub fn run_schedules(
    core: &Arc<Core>,
    schedules: &ScheduleRegistry,
    mut tick: ScheduleTick<'_, Error>,
) -> Result<Vec<Fired>, Error> {
    core.require_open()?;
    let _ticking = begin_tick(core, tick.branch)?;
    let (fault, mut first) = (Fault::default(), None);
    let run = |id, tx: &mut Tx, occurrence: &Occurrence| {
        let handler =
            (schedules.handler(core, id)).ok_or(worth_relational::Error::UnknownAction(id))?;
        let call = || handler(core, tx, occurrence);
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(call))
            .unwrap_or_else(|_| Err(worth_exec::Error::WorkerPanicked { index: 0 }.into()))
            .map_err(|error| schedule_fault(&fault, id, error))
    };
    let branch = tick.branch;
    let mut report = |id, error| report_schedule(&mut tick, (&fault, &mut first), id, error);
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
