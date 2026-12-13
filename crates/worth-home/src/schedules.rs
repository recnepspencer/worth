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
use worth_id::BranchId;
use worth_signal::Tick;

use super::publish::{CommitOutcome, Receipt};
use super::Home;
use crate::Error;
use worth_relational::DbRoot;
use worth_relational::{admit, FireScheduleOp, GatePass};
use worth_relational::{
    due, frontier_key, schedule_key, schedules_range, tick_of, Definition, Due, Frontier,
    Occurrence,
};
use worth_relational::{posture_key, Cell, HomePosture, SchedulePosture};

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
    /// occurrence conflicts with it.
    pub fn fire_due(&self, branch: BranchId) -> Result<Vec<Fired>, Error> {
        // The fence comes before the schedules are even listed, so a
        // closing or closed home refuses every call with `HomeClosed`,
        // whether or not the branch has anything to fire. Listing publishes
        // nothing, so this pass is spent here; each firing below is
        // admitted again on its own.
        admit::<FireScheduleOp>(&self.shared.admission)?;
        let definitions = Self::definitions(&*self.root()?, branch)?;
        let now = tick_of(self.now()?);
        if definitions.is_empty() {
            return Ok(Vec::new());
        }
        let mut fired = Vec::new();
        for listed in definitions {
            for _ in 0..MAX_CATCH_UP {
                // Each firing is one operation, admitted on its own.
                let pass = admit::<FireScheduleOp>(&self.shared.admission)?;
                let mut tx = self.begin_tx(&pass, branch, None)?;
                // Draft::get records the stamp (including absence). The ordinary
                // home read fence in admit_prepared rejects even pause/resume
                // between admission and publication, including activation.
                let posture =
                    HomePosture::from_cell(tx.schedule_draft().get(&posture_key())?.as_ref())?;
                if posture.schedules == SchedulePosture::Paused {
                    return Ok(fired);
                }
                let Some(stored) = tx.edit_draft().get(&schedule_key(listed.spec.id()))? else {
                    break;
                };
                let definition = Definition::decode(listed.spec.id(), &stored)?;
                if let Some(actor) = definition.actor {
                    tx.bind_schedule(Audience::new(actor, branch, self.now()?));
                }
                let key = frontier_key(definition.spec.id(), branch);
                let seen = tx.schedule_draft().get(&key)?;
                let (decision, activation) = timing(&definition, seen, now)?;
                match decision {
                    Due::Fire {
                        occurrence,
                        frontier: next,
                        ..
                    } => {
                        let action = self
                            .shared
                            .actions
                            .read()
                            .map_err(|_| Error::Poisoned)?
                            .get(&definition.spec.action())
                            .cloned();
                        let action =
                            action.ok_or(Error::UnknownAction(definition.spec.action()))?;
                        tx.schedule_draft().put(key, next.cell())?;
                        let base = tx.opening_root().clone();
                        let outcome = match action(&mut tx, &occurrence) {
                            Ok(()) => self.commit_checked(
                                &pass,
                                tx,
                                super::publish::group::FenceCheck::Ordinary,
                            ),
                            // The definer's rights refused the handler itself:
                            // a row it may no longer see or a write it may no
                            // longer make proves nothing happened, as a commit
                            // those rights refuse does.
                            Err(refused @ (Error::Authz(_) | Error::UnknownEntity(_))) => {
                                drop(tx);
                                CommitOutcome::ProvenNoEffect(refused)
                            }
                            Err(other) => return Err(other),
                        };
                        let (receipt, refused) = match outcome {
                            CommitOutcome::ProvenNoEffect(
                                refused @ (Error::Authz(_) | Error::UnknownEntity(_)),
                            ) => {
                                let receipt = self.refuse(&pass, base, branch, key, &next)?;
                                (receipt, Some(refused))
                            }
                            outcome @ (CommitOutcome::Committed(_)
                            | CommitOutcome::ProvenNoEffect(_)
                            | CommitOutcome::Indeterminate(_)) => (outcome.into_result()?, None),
                        };
                        fired.push(Fired {
                            occurrence,
                            receipt,
                            refused,
                        });
                    }
                    Due::Wait(_) => {
                        if let Some(origin) = activation {
                            tx.schedule_draft().put(key, origin.cell())?;
                            self.commit_checked(
                                &pass,
                                tx,
                                super::publish::group::FenceCheck::Ordinary,
                            )
                            .into_result()?;
                        }
                        break;
                    }
                }
            }
        }
        Ok(fired)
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
    stored: Option<Cell>,
    now: Tick,
) -> Result<(Due, Option<Frontier>), Error> {
    if let Some(cell) = stored {
        let prior = Frontier::decode(&cell)?;
        if prior.generation == definition.generation {
            return Ok((due(definition, &prior, now)?, None));
        }
    }
    let origin = Frontier::activated(definition, now);
    Ok((due(definition, &origin, now)?, Some(origin)))
}
