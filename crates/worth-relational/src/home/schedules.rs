//! Firing schedules. Each firing is one atomic commit: the action's branch
//! writes, its enqueued effects and the advanced durable frontier. The
//! frontier is read through the transaction, so two workers racing to fire
//! the same occurrence conflict and exactly one commits.

use worth_id::BranchId;
use worth_signal::Tick;

use super::publish::Receipt;
use super::Home;
use crate::time::{
    due, frontier_key, schedules_range, tick_of, Definition, Due, Frontier, Occurrence,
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
}

impl Home {
    fn definitions(&self, branch: BranchId) -> Result<Vec<Definition>, Error> {
        let root = self.root()?;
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

    fn frontier(
        &self,
        definition: &Definition,
        branch: BranchId,
        now: Tick,
    ) -> Result<(Frontier, bool), Error> {
        let stored = self
            .root()?
            .home_rows
            .get(&frontier_key(definition.spec.id, branch))?
            .map(|row| Frontier::decode(row.cell()))
            .transpose()?;
        Ok(match stored {
            Some(frontier) if frontier.generation == definition.generation => (frontier, false),
            _ => (Frontier::activated(definition, now), true),
        })
    }

    /// Fires every occurrence of `branch`'s schedules due now.
    pub fn fire_due(&self, branch: BranchId) -> Result<Vec<Fired>, Error> {
        let now = tick_of(self.now()?);
        let mut fired = Vec::new();
        for definition in self.definitions(branch)? {
            for _ in 0..MAX_CATCH_UP {
                let (frontier, activated) = self.frontier(&definition, branch, now)?;
                let key = frontier_key(definition.spec.id, branch);
                let mut tx = self.begin(branch)?;
                tx.home.get(&key)?;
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
                        action(&mut tx, &occurrence)?;
                        fired.push(Fired {
                            occurrence,
                            receipt: self.commit(tx).into_result()?,
                        });
                    }
                    Due::Wait(_) => {
                        if activated {
                            tx.home.put(key, frontier.cell())?;
                            self.commit(tx).into_result()?;
                        }
                        break;
                    }
                }
            }
        }
        Ok(fired)
    }

    /// The earliest tick at which one of `branch`'s schedules is due.
    pub fn next_wake(&self, branch: BranchId) -> Result<Option<Tick>, Error> {
        let now = tick_of(self.now()?);
        let mut earliest: Option<Tick> = None;
        for definition in self.definitions(branch)? {
            let (frontier, _) = self.frontier(&definition, branch, now)?;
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
