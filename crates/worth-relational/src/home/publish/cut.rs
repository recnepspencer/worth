//! A private prefix of accepted publications. Each fence sees the last
//! successful splice. Nothing enters the writer or the checkpoint suffix
//! until the WAL has assigned the whole consecutive range.

use std::sync::Arc;
use worth_id::{CommitSeq, Stamp};
use worth_store::{Error as StoreError, Store};

use super::{Decided, Prepared, Requirements};
use crate::commit::{splice, DbRoot, LogPosition, RootDelta, Staged};
use crate::home::blob_gc::Reachability;
use crate::home::group::Waiting;
use crate::home::lanes::LaneSet;
use crate::home::posture::PostureWakes;
use crate::home::shown::Showing;
use crate::home::{CommitOutcome, Home, Receipt};
use crate::lifecycle::{GatePass, GatedOp};
use crate::rows::{SystemCluster, PRESENCE};
use crate::Error;

// Count each primary row once. Cluster presence mirrors a directory
// placement, just as the expiry index mirrors its lease.
fn changes(staged: &Staged) -> usize {
    let branch = staged
        .changes
        .iter()
        .filter(|row| {
            row.key.aspect() != PRESENCE || SystemCluster::of(row.key.cluster()).is_some()
        })
        .count();
    let home = staged
        .steps
        .iter()
        .filter_map(|step| {
            if let crate::commit::Step::Home {
                writes, effects, ..
            } = step
            {
                Some(
                    writes
                        .iter()
                        .filter(|w| w.key.cluster() != SystemCluster::LeaseExpiries.id())
                        .count()
                        + effects.len(),
                )
            } else {
                None
            }
        })
        .sum::<usize>();
    (branch + home).max(1)
}

pub(super) struct Step {
    pub(super) bytes: Vec<u8>,
    pub(super) staged: Arc<Staged>,
    pub(super) at: LogPosition,
    pub(super) showing: Showing,
}

pub(super) struct Cut {
    pub(super) root: Arc<DbRoot>,
    pub(super) last: u64,
    pub(super) bytes: usize,
    pub(super) steps: Vec<Step>,
    pub(super) reconcile: bool,
    pub(super) charges: Option<Vec<worth_store::BlobCharges>>,
    pub(super) maintenance: bool,
    pub(super) opening: bool,
    pub(super) produced: std::collections::BTreeMap<worth_store::BlobId, Vec<u8>>,
}

impl Cut {
    pub(super) fn new(home: &Home, root: &Arc<DbRoot>, maintenance: bool) -> Result<Self, Error> {
        let mut cut = Self {
            opening: !home.owns_flights(root),
            produced: Default::default(),
            root: root.clone(),
            last: home.store().last_lsn().get(),
            bytes: 0,
            steps: Vec::new(),
            reconcile: false,
            // Enrollment starts under the writer. A provisional hold can
            // disappear, but a cut must charge every record or none.
            charges: home.store().archive_holding().then(Vec::new),
            maintenance,
        };
        if cut.opening {
            let number = root
                .incarnation
                .get()
                .checked_add(1)
                .ok_or(Error::Corrupt("incarnation exhausted"))?;
            let prefix = home.prepare(&cut.root, &LaneSet::none(), &mut |_| {
                Ok::<_, Error>(Some((
                    RootDelta::Incarnation {
                        number,
                        declarations: home.shared.declarations.binding,
                        bootstrap: None,
                    },
                    None,
                )))
            });
            cut.accept(home, prefix, Requirements::default())?
                .into_result()?;
        }
        Ok(cut)
    }

    pub(super) fn empty(&self) -> bool {
        self.steps.len() == usize::from(self.opening)
    }

    pub(super) fn accept<E>(
        &mut self,
        home: &Home,
        decided: Decided<E>,
        checks: Requirements,
    ) -> Result<CommitOutcome, E> {
        let result = match decided {
            Decided::Ready(prepared) => self.add(home, prepared, checks),
            Decided::Nothing => home
                .check_publication_time(&checks.observations, checks.lease_deadline)
                .map(|()| Receipt::unchanged()),
            Decided::Refused(error) => return Err(error),
            Decided::NoEffect(error) => Err(error),
        };
        Ok(match result {
            Ok(receipt) => CommitOutcome::Committed(receipt),
            Err(error) => CommitOutcome::ProvenNoEffect(error),
        })
    }

    fn add(
        &mut self,
        home: &Home,
        mut prepared: Prepared,
        checks: Requirements,
    ) -> Result<Receipt, Error> {
        // This is the last size refusal with proof of no effect. The same
        // error from media during append or receipt publication is ambiguous.
        Store::validate_record(&prepared.bytes)?;
        let lsn = self.last.checked_add(1).ok_or(StoreError::Exhausted)?;
        let at = LogPosition {
            lsn,
            stamp: Stamp::new(
                home.shared
                    .deferred
                    .as_ref()
                    .map_or_else(|| home.store().epoch(), |d| d.epoch),
                CommitSeq::new(lsn),
            ),
        };
        let mut next = (*self.root).clone();
        let effects = splice(&mut next, &mut prepared.staged, at)?;
        // The decision point. Release all revision locks before any I/O.
        home.check_publication_time(&checks.observations, checks.lease_deadline)?;
        if let Some(charges) = &mut self.charges {
            let logged = Reachability::logged(&prepared.bytes)?;
            charges.push(Reachability::suffix(&next, &logged.delta)?);
        }
        self.produced.extend(checks.produced);
        let staged = Arc::new(prepared.staged);
        let showing = Showing {
            posture: home.posture_change(lsn, &staged, (&self.root, &next)),
            ready: !self.opening && !prepared.sync,
            ordered: staged.touches_home() || staged.moves_branch_set(),
        };
        let receipt = Receipt {
            commit: staged.commit,
            branch: staged.branch,
            lsn,
            effects,
            ..Receipt::unchanged()
        };
        self.reconcile |= staged.moves_reconciliation(&self.root);
        self.last = lsn;
        self.root = Arc::new(next);
        self.bytes += prepared.bytes.len();
        self.steps.push(Step {
            bytes: prepared.bytes,
            staged,
            at,
            showing,
        });
        Ok(receipt)
    }
}

impl Home {
    pub(in crate::home) fn publish_group<Op: GatedOp>(
        &self,
        pass: &GatePass<Op>,
        lanes: &LaneSet,
        group: Vec<Waiting>,
        wakes: &mut PostureWakes,
    ) {
        let mut waiting = group.into_iter();
        while !waiting.as_slice().is_empty() {
            let (writer, mut cut) = match self.enter_writer(pass).and_then(|writer| {
                let cut = Cut::new(self, &writer.root, false)?;
                Ok((writer, cut))
            }) {
                Ok(pair) => pair,
                Err(error) => {
                    for mut caller in waiting {
                        caller.outcome = Some(CommitOutcome::ProvenNoEffect(error.clone()));
                        caller.finish();
                    }
                    return;
                }
            };
            let mut count = 0;
            let mut used = 0;
            for caller in waiting.as_mut_slice() {
                let action = &mut caller.action;
                let decided = if action.fence.admits(self.lifecycle()) {
                    self.prepare(&cut.root, lanes, &mut action.decide)
                } else {
                    Decided::NoEffect(Error::HomeClosed)
                };
                // Leave an oversized action intact in a cut of its own.
                // Re-decide the boundary action after the preceding sync.
                let cost = if let Decided::Ready(prepared) = &decided {
                    let cost = changes(&prepared.staged);
                    if !cut.empty()
                        && (cut.bytes + prepared.bytes.len() > Store::MAX_BATCH_BYTES
                            || used + cost > Store::MAX_BATCH_RECORDS)
                    {
                        break;
                    }
                    cost
                } else {
                    0
                };
                caller.outcome = Some(
                    cut.accept(self, decided, std::mem::take(&mut action.checks))
                        .unwrap_or_else(CommitOutcome::ProvenNoEffect),
                );
                if caller
                    .outcome
                    .as_ref()
                    .is_some_and(CommitOutcome::is_committed)
                {
                    used += cost;
                }
                count += 1;
                if cut.opening && !cut.empty() {
                    break;
                }
            }
            let result = cut.flush(self, writer, wakes);
            // Consuming the completed prefix sends its replies now. An
            // unwind in a later cut can only fail the remaining waiters.
            for mut caller in waiting.by_ref().take(count) {
                if let Err(failed) = &result
                    && caller
                        .outcome
                        .as_ref()
                        .is_some_and(CommitOutcome::is_committed)
                {
                    caller.outcome = Some(failed.outcome());
                }
                caller.finish();
            }
        }
    }
}
