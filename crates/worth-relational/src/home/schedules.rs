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

use super::receipt::{CommitOutcome, Receipt};
use super::Home;
use crate::lifecycle::{admit, FireScheduleOp, GatePass};
use crate::rows::Cell;
use crate::time::{
    due, frontier_key, schedule_key, schedules_range, tick_of, Definition, Due, Frontier,
    Occurrence,
};
use crate::Error;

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
    fn definitions(&self, branch: BranchId) -> Result<Vec<Definition>, Error> {
        let root = self.root()?;
        if !root.reference(branch)?.is_live() {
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
        let now = tick_of(self.now()?);
        let mut fired = Vec::new();
        for listed in self.definitions(branch)? {
            for _ in 0..MAX_CATCH_UP {
                // Each firing is one operation, admitted on its own.
                let pass = admit::<FireScheduleOp>(&self.shared.admission)?;
                let mut tx = self.begin_tx(&pass, branch, None)?;
                let Some(stored) = tx.rows.get(&schedule_key(listed.spec.id))? else {
                    break;
                };
                let definition = Definition::decode(listed.spec.id, &stored)?;
                if let Some(actor) = definition.actor {
                    tx.actor = Some(Audience::new(actor, branch, self.now()?));
                }
                let key = frontier_key(definition.spec.id, branch);
                let seen = tx.home.get(&key)?;
                let (frontier, activated) = frontier(&definition, seen.clone(), now)?;
                match due(&definition, &frontier, now)? {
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
                            .get(&definition.spec.action)
                            .cloned();
                        let action = action.ok_or(Error::UnknownAction(definition.spec.action))?;
                        tx.home.put(key, next.cell())?;
                        let outcome = match action(&mut tx, &occurrence) {
                            Ok(()) => self.commit_checked(&pass, tx, |_| Ok(())),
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
                                let Some(receipt) =
                                    self.refuse(&pass, branch, key, seen.as_ref(), &next)?
                                else {
                                    continue;
                                };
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
                        if activated {
                            tx.home.put(key, frontier.cell())?;
                            self.commit_checked(&pass, tx, |_| Ok(())).into_result()?;
                        }
                        break;
                    }
                }
            }
        }
        Ok(fired)
    }

    /// Moves a refused occurrence's frontier from what was `seen` to `next` and
    /// writes nothing else; `None` when another firing moved it first.
    fn refuse(
        &self,
        pass: &GatePass<FireScheduleOp>,
        branch: BranchId,
        key: crate::rows::RowKey,
        seen: Option<&Cell>,
        next: &Frontier,
    ) -> Result<Option<Receipt>, Error> {
        let mut tx = self.begin_tx(pass, branch, None)?;
        if tx.home.get(&key)?.as_ref() != seen {
            return Ok(None);
        }
        tx.home.put(key, next.cell())?;
        self.commit_checked(pass, tx, |_| Ok(()))
            .into_result()
            .map(Some)
    }

    /// The earliest tick at which one of `branch`'s schedules is due.
    pub fn next_wake(&self, branch: BranchId) -> Result<Option<Tick>, Error> {
        let now = tick_of(self.now()?);
        let root = self.root()?;
        let mut earliest: Option<Tick> = None;
        for definition in self.definitions(branch)? {
            let stored = root
                .home_rows
                .get(&frontier_key(definition.spec.id, branch))?
                .map(|row| row.cell().clone());
            let (frontier, _) = frontier(&definition, stored, now)?;
            let wake = match due(&definition, &frontier, now)? {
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

/// The stored frontier of `definition`, or a fresh one activated now when
/// none is stored or the schedule was redefined since; `true` when fresh.
fn frontier(
    definition: &Definition,
    stored: Option<Cell>,
    now: Tick,
) -> Result<(Frontier, bool), Error> {
    let stored = stored.map(|cell| Frontier::decode(&cell)).transpose()?;
    Ok(match stored {
        Some(frontier) if frontier.generation == definition.generation => (frontier, false),
        _ => (Frontier::activated(definition, now), true),
    })
}
