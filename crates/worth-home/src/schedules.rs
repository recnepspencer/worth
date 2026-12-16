//! Firing schedules. Each firing is one atomic commit: the action's branch
//! writes, its enqueued effects and the advanced durable frontier. The
//! frontier is read through the transaction, so two workers racing to fire
//! the same occurrence conflict and exactly one commits. A firing runs as
//! the principal that defined the schedule; when that principal's rights
//! no longer admit it — its handler meets a row the principal may no
//! longer see, or its commit a write it may no longer make — the
//! occurrence is refused terminally: the frontier still moves past it,
//! nothing else is written, and the branch's other schedules still fire.

use worth_authz::Audience;
use worth_id::{BranchId, EntityId};
use worth_signal::Tick;

use super::occurrence::{due, frontier_key, tick_of, Due, Frontier, Occurrence};
use super::publish::{CommitOutcome, Receipt};
use super::Home;
use crate::Error;
use worth_relational::{admit, FireScheduleOp, GatePass};
use worth_relational::{posture_key, HomePosture, SchedulePosture, StoredCell};
use worth_relational::{schedule_key, schedules_range, Definition};
use worth_relational::{DbRoot, Tx};

/// Bounds one call's catch-up firings of one schedule.
const MAX_CATCH_UP: usize = 1024;

/// One firing and the commit that recorded it.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Fired {
    pub occurrence: Occurrence,
    pub receipt: Receipt,
    /// Why the defining principal's rights refused this occurrence (an
    /// authorization refusal, or an entity it may no longer see); its
    /// receipt then records only the advanced frontier.
    pub refused: Option<Error>,
}

/// A branch to tick, optionally reporting each schedule failure.
/// A fatal failure is also returned immediately to the caller.
/// With a bare branch, landed receipts take precedence over the first error.
// v2-guard: plain-data
pub struct ScheduleTick<'a, E> {
    pub branch: BranchId,
    pub on_error: Option<&'a mut dyn FnMut(EntityId, E)>,
}

impl<E> From<BranchId> for ScheduleTick<'_, E> {
    fn from(branch: BranchId) -> Self {
        Self {
            branch,
            on_error: None,
        }
    }
}

/// What runs one firing: its spine action id, transaction and occurrence.
type ScheduleRun<'a> = dyn Fn(u64, &mut Tx, &Occurrence) -> Result<(), Error> + 'a;

/// A tick and what runs each of its firings: the registered action, or
/// `run` in its place, so what a firing raises travels back to that call.
// v2-guard: plain-data
pub struct Firing<'a> {
    pub tick: ScheduleTick<'a, Error>,
    pub run: Option<&'a ScheduleRun<'a>>,
}

impl<'a> From<ScheduleTick<'a, Error>> for Firing<'a> {
    fn from(tick: ScheduleTick<'a, Error>) -> Self {
        Self { tick, run: None }
    }
}

impl From<BranchId> for Firing<'_> {
    fn from(branch: BranchId) -> Self {
        ScheduleTick::from(branch).into()
    }
}

impl Home {
    fn definitions(root: &DbRoot, branch: BranchId) -> Result<Vec<Definition>, Error> {
        if !root.reference(branch)?.is_live()
            || HomePosture::of(&root.home_rows)?.schedules == SchedulePosture::Paused
        {
            return Ok(Vec::new());
        }
        let mut definitions = Vec::new();
        let mut failed = None;
        root.head(branch)?
            .snapshot
            .rows
            .scan(&schedules_range(), |key, row| {
                match Definition::decode(key.entity(), row.cell()) {
                    Ok(definition) => definitions.push(definition),
                    Err(error) => failed = Some(error),
                }
            })?;
        failed.map_or(Ok(definitions), Err)
    }

    /// Fires every occurrence of `branch`'s schedules due now. Each firing
    /// reads the definition and the frontier through its own transaction,
    /// so it decides from one snapshot and a racing firing of the same
    /// occurrence conflicts with it. A [`Firing`] with `run` runs that in
    /// place of each registered action.
    pub fn fire_due<'a>(&self, firing: impl Into<Firing<'a>>) -> Result<Vec<Fired>, Error> {
        self.fire_listed(firing.into(), &|pass, mut tx, id, now, run| {
            // Read posture through the transaction so even a pause and
            // resume between admission and publication invalidates it.
            let posture =
                HomePosture::from_cell(tx.schedule_draft().get(&posture_key())?.as_ref())?;
            if posture.schedules == SchedulePosture::Paused {
                return Ok(None);
            }
            let Some((action, decision, activation)) = self.read_schedule(&mut tx, id, now)? else {
                return Ok(None);
            };
            match decision {
                Due::Fire {
                    occurrence,
                    frontier: next,
                } => (self.fire_once(pass, tx, (action, run), occurrence, next)).map(Some),
                Due::Wait(_) => {
                    if let Some(origin) = activation {
                        self.activate(pass, tx, id, origin)?;
                    }
                    Ok(None)
                }
            }
        })
    }

    /// List once, then admit each attempt independently. Only the failed
    /// definition stops catching up after a recoverable refusal.
    fn fire_listed(
        &self,
        Firing { mut tick, run }: Firing<'_>,
        fire: &dyn Fn(
            &GatePass<FireScheduleOp>,
            Tx,
            EntityId,
            Tick,
            &ScheduleRun<'_>,
        ) -> Result<Option<Fired>, Error>,
    ) -> Result<Vec<Fired>, Error> {
        let registered = |action: u64, tx: &mut Tx, occurrence: &Occurrence| {
            self.registered(action)?(tx, occurrence)
        };
        let run = run.unwrap_or(&registered);
        admit::<FireScheduleOp>(&self.shared.admission)?;
        let definitions = Self::definitions(&*self.root()?, tick.branch)?;
        let now = tick_of(self.now()?);
        let mut fired = Vec::new();
        let mut first = None;
        for listed in definitions {
            let id = listed.spec.id();
            let attempt = || {
                let pass = admit::<FireScheduleOp>(&self.shared.admission)?;
                let tx = self.begin_tx(&pass, tick.branch, None)?;
                fire(&pass, tx, id, now, run)
            };
            for _ in 0..MAX_CATCH_UP {
                match attempt() {
                    Ok(Some(receipt)) => fired.push(receipt),
                    Ok(None) => break,
                    Err(error) => {
                        if error.is_fatal() {
                            if let Some(on_error) = &mut tick.on_error {
                                on_error(id, error.clone());
                            }
                            return Err(error);
                        }
                        if let Some(on_error) = &mut tick.on_error {
                            on_error(id, error);
                        } else {
                            first.get_or_insert(error);
                        }
                        break;
                    }
                }
            }
        }
        if fired.is_empty()
            && let Some(error) = first
        {
            return Err(error);
        }
        Ok(fired)
    }

    fn read_schedule(
        &self,
        tx: &mut Tx,
        id: EntityId,
        now: Tick,
    ) -> Result<Option<(u64, Due, Option<Frontier>)>, Error> {
        let Some(stored) = tx.edit_draft().get(&schedule_key(id))? else {
            return Ok(None);
        };
        let definition = Definition::decode(id, &stored)?;
        let branch = tx.branch();
        if let Some(actor) = definition.actor {
            tx.bind_schedule(Audience::new(actor, branch, self.now()?));
        }
        let seen = tx.schedule_draft().get(&frontier_key(id, branch))?;
        let (decision, activation) = timing(&definition, seen, now)?;
        Ok(Some((definition.spec.action(), decision, activation)))
    }

    fn activate(
        &self,
        pass: &GatePass<FireScheduleOp>,
        mut tx: Tx,
        id: EntityId,
        origin: Frontier,
    ) -> Result<(), Error> {
        let key = frontier_key(id, tx.branch());
        tx.schedule_draft().put(key, origin.cell())?;
        self.commit_checked(pass, tx, super::publish::group::FenceCheck::Ordinary)
            .into_result()
            .map(drop)
    }

    fn fire_once(
        &self,
        pass: &GatePass<FireScheduleOp>,
        mut tx: Tx,
        action: (u64, &ScheduleRun<'_>),
        occurrence: Occurrence,
        next: Frontier,
    ) -> Result<Fired, Error> {
        let branch = tx.branch();
        let key = frontier_key(occurrence.schedule(), branch);
        tx.schedule_draft().put(key, next.cell())?;
        let base = tx.opening_root().clone();
        let outcome = self.run_action(pass, tx, action, &occurrence)?;
        let (receipt, refused) = if let CommitOutcome::ProvenNoEffect(
            refused @ (Error::Authz(_) | Error::UnknownEntity(_)),
        ) = outcome
        {
            (self.refuse(pass, base, branch, key, &next)?, Some(refused))
        } else {
            (outcome.into_result()?, None)
        };
        Ok(Fired {
            occurrence,
            receipt,
            refused,
        })
    }

    /// A handler refusal drops the entire draft. Only a refusal of the
    /// definer's rights will advance the frontier in a separate transaction.
    fn run_action(
        &self,
        pass: &GatePass<FireScheduleOp>,
        mut tx: Tx,
        (id, run): (u64, &ScheduleRun<'_>),
        occurrence: &Occurrence,
    ) -> Result<CommitOutcome, Error> {
        Ok(match run(id, &mut tx, occurrence) {
            Ok(()) => self.commit_checked(pass, tx, super::publish::group::FenceCheck::Ordinary),
            Err(error) => CommitOutcome::ProvenNoEffect(error),
        })
    }

    /// Discard the refused edits but retain the attempt's original snapshot.
    /// A fresh admission here could spend work across a pause and resume.
    fn refuse(
        &self,
        pass: &GatePass<FireScheduleOp>,
        base: std::sync::Arc<DbRoot>,
        branch: BranchId,
        key: worth_relational::RowKey,
        next: &Frontier,
    ) -> Result<Receipt, Error> {
        let mut tx = self.begin_on(pass, base, branch, None)?;
        tx.schedule_draft().get(&posture_key())?;
        tx.schedule_draft().get(&key)?;
        tx.schedule_draft().put(key, next.cell())?;
        self.commit_checked(pass, tx, super::publish::group::FenceCheck::Ordinary)
            .into_result()
    }

    /// The earliest tick at which one of `branch`'s schedules is due.
    pub fn next_wake(&self, branch: BranchId) -> Result<Option<Tick>, Error> {
        admit::<FireScheduleOp>(&self.shared.admission)?;
        let root = self.root()?;
        Self::schedule_deadline(&root, branch, tick_of(self.now()?))
    }

    pub(super) fn schedule_deadline(
        root: &DbRoot,
        branch: BranchId,
        now: Tick,
    ) -> Result<Option<Tick>, Error> {
        let definitions = Self::definitions(root, branch)?;
        let mut earliest: Option<Tick> = None;
        for definition in definitions {
            let stored = root
                .home_rows
                .get(&frontier_key(definition.spec.id(), branch))?
                .map(|row| row.cell().clone());
            let (decision, activation) = timing(&definition, stored, now)?;
            // Activation writes the durable origin. Waiting for the first
            // period before doing that would slide the origin on every read.
            if activation.is_some() {
                return Ok(Some(now));
            }
            let wake = match decision {
                Due::Fire { .. } => Some(now),
                Due::Wait(until) => until,
            };
            earliest = match (earliest, wake) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            };
        }
        Ok(earliest)
    }
}

/// Both planning and firing decide from the same generation. A new
/// definition also needs its origin persisted if it does not fire yet.
fn timing(
    definition: &Definition,
    stored: Option<StoredCell>,
    now: Tick,
) -> Result<(Due, Option<Frontier>), Error> {
    if let Some(cell) = stored {
        let prior = Frontier::decode(cell.fields()?)?;
        if prior.generation == definition.generation {
            return Ok((due(definition, &prior, now)?, None));
        }
    }
    let origin = Frontier::activated(definition, now);
    Ok((due(definition, &origin, now)?, Some(origin)))
}
