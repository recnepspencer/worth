//! The release boundary. Candidates, including refusals and empty
//! decisions, stay here until their exact basis can be justified.
mod batch;
mod decide;
mod provider;
use super::{Decided, Prepared};
use crate::{
    close::WriterGuard,
    lanes::LaneSet,
    publish::group::{Submission, Waiting},
    shown::Need,
    CommitOutcome, Error, Home,
};
use batch::{Batch, Failure};
pub(crate) use provider::ProviderCall;
pub(super) use provider::ReplyExpiry;
pub use provider::{Dispatch, Probe, ProviderAttempt};
use std::sync::Arc;
use worth_id::{BranchId, CommitId, Stamp};
use worth_relational::{
    BranchHead, CommitStage, DbRoot, DerivedReport, GatePass, GatedOp, LogPosition, PendingSpends,
    Staged, SystemCluster, PRESENCE,
};

/// What a committed delta did.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Receipt {
    attempts: u8,
    head: Option<BranchHead>,
    stamp: Stamp,
    need: Option<Need>,
    effects: Vec<u64>,
    derived: DerivedReport,
    stages: Vec<CommitStage>,
}
impl Receipt {
    /// Number of transaction attempts that led to this publication.
    pub fn attempts(&self) -> u8 {
        self.attempts
    }
    #[must_use]
    pub fn with_attempts(mut self, attempts: u8) -> Self {
        self.attempts = attempts;
        self
    }

    /// The exact reference after this decision, before later writes in the same batch.
    pub fn head(&self) -> Option<BranchHead> {
        self.head
    }

    /// The commit published, or the branch head moved to.
    pub fn commit(&self) -> Option<CommitId> {
        self.head.map(|head| head.head())
    }
    pub fn branch(&self) -> Option<BranchId> {
        self.head.map(|head| head.branch())
    }
    /// The WAL position of the record; `0` when nothing was written.
    pub fn lsn(&self) -> u64 {
        self.stamp.seq().get()
    }
    /// The confirmed record position, or zero for an unchanged action.
    pub fn stamp(&self) -> Stamp {
        self.stamp
    }
    /// The ids of the effects the delta enqueued.
    pub fn effects(&self) -> &[u64] {
        &self.effects
    }
    /// Whether anything was published.
    pub fn changed(&self) -> bool {
        self.stamp != Stamp::ZERO
    }
    /// What settling the commit's derived outputs did.
    pub fn derived(&self) -> DerivedReport {
        self.derived
    }
    /// The commit pipeline's stages this commit ran, in order.
    pub fn stages(&self) -> &[CommitStage] {
        &self.stages
    }
}
#[derive(Default)]
pub(crate) struct Details {
    pub(crate) unchanged_head: Option<BranchHead>,
    pub(crate) derived: DerivedReport,
    pub(crate) stages: Vec<CommitStage>,
    /// Landed with the change, once its cut has flushed.
    pub(crate) spends: PendingSpends,
}

struct Change {
    head: Option<BranchHead>,
    at: LogPosition,
    effects: Vec<u64>,
    need: Need,
}

enum Basis {
    Published(Arc<DbRoot>),
    Writer { through: u64 },
}
impl Basis {
    fn root<'a>(&'a self, writer: &'a Arc<DbRoot>) -> &'a DbRoot {
        match self {
            Self::Published(root) => root,
            Self::Writer { .. } => writer,
        }
    }
    fn writer(writer: &crate::Writer) -> Self {
        match writer.shown.pending_through() {
            Some(through) => Self::Writer { through },
            None => Self::Published(writer.root.clone()),
        }
    }
}

struct Candidate<E, T> {
    basis: Basis,
    value: DecisionValue<E, T>,
    details: Details,
}

enum DecisionValue<E, T> {
    Change(Change, T),
    Unchanged(T),
    Refused(E),
    NoEffect(Error),
}

enum Released<T> {
    Applied(Receipt, T),
    Unchanged(Receipt, T),
    ProvenNoEffect(Error),
    Indeterminate(Error),
}
impl From<Released<()>> for CommitOutcome {
    fn from(released: Released<()>) -> Self {
        match released {
            Released::Applied(receipt, ()) | Released::Unchanged(receipt, ()) => {
                Self::Committed(receipt)
            }
            Released::ProvenNoEffect(error) => Self::ProvenNoEffect(error),
            Released::Indeterminate(error) => Self::Indeterminate(error),
        }
    }
}

struct Cut<'a, E, T> {
    home: &'a Home,
    writer: WriterGuard<'a>,
    batch: Batch,
    candidates: Vec<Candidate<E, T>>,
}
impl<'a, E, T> Cut<'a, E, T> {
    fn new(home: &'a Home, writer: WriterGuard<'a>, maintenance: bool) -> Result<Self, Error> {
        let batch = Batch::new(home, &writer, maintenance)?;
        Ok(Self {
            home,
            writer,
            batch,
            candidates: Vec::new(),
        })
    }
    /// The basis of the cut's first decision. A deferred incarnation is
    /// a predecessor inside this cut, logged only with its successors.
    fn basis(&self) -> Basis {
        if self.batch.opening() {
            Basis::Writer {
                through: self.batch.last,
            }
        } else {
            Basis::writer(&self.writer)
        }
    }
    fn accept(
        &mut self,
        basis: Basis,
        decided: Decided<E>,
        answer: T,
        details: Details,
        action: Option<&Submission>,
    ) -> bool {
        let value = match decided {
            Decided::Ready(prepared) => match self.batch.add(self.home, prepared, action) {
                Ok(Some(change)) => DecisionValue::Change(change, answer),
                Ok(None) => DecisionValue::Unchanged(answer),
                Err(error) => DecisionValue::NoEffect(error),
            },
            Decided::Nothing(movement) => {
                match self.home.check_publication_time(
                    action,
                    (&self.batch.root, &self.batch.root),
                    &movement,
                    &self.batch.reply,
                    self.batch.maintenance,
                    false,
                ) {
                    Ok(_) => match movement.check_stop() {
                        Ok(()) => DecisionValue::Unchanged(answer),
                        Err(error) => DecisionValue::NoEffect(error),
                    },
                    Err(error) => DecisionValue::NoEffect(error),
                }
            }
            Decided::Refused(error) => DecisionValue::Refused(error),
            Decided::NoEffect(error) => DecisionValue::NoEffect(error),
        };
        let changed = matches!(value, DecisionValue::Change(..));
        self.candidates.push(Candidate {
            basis,
            value,
            details,
        });
        changed
    }
    fn resolve(self, wakes: &mut Vec<worth_signal::Wakes>) -> Vec<Result<Released<T>, E>> {
        let start = self.batch.start;
        let result = self.batch.flush(self.home, self.writer, wakes);
        self.candidates
            .into_iter()
            .map(|candidate| {
                let Candidate {
                    basis,
                    value,
                    details,
                } = candidate;
                let receipt = |change: Option<Change>| Receipt {
                    attempts: 1,
                    head: change
                        .as_ref()
                        .and_then(|c| c.head)
                        .or(details.unchanged_head),
                    stamp: change.as_ref().map_or(Stamp::ZERO, |c| c.at.stamp),
                    need: change.as_ref().map(|c| c.need),
                    effects: change.map_or_else(Vec::new, |c| c.effects),
                    derived: details.derived,
                    stages: details.stages,
                };
                if !matches!(value, DecisionValue::Change(..))
                    && let Basis::Writer { through } = basis
                {
                    // Only a strict group has predecessors inside this cut. Its own successful
                    // flush proves their installation, even if another writer has since failed.
                    let supported = if through > start {
                        result.is_ok()
                    } else {
                        self.home
                            .await_shown(|shown| shown.shows_prefix(through))
                            .is_ok()
                    };
                    if !supported {
                        return Ok(Released::ProvenNoEffect(Error::DecisionUnavailable));
                    }
                }
                match value {
                    DecisionValue::Unchanged(answer) => {
                        Ok(Released::Unchanged(receipt(None), answer))
                    }
                    DecisionValue::Refused(error) => Err(error),
                    DecisionValue::NoEffect(error) => Ok(Released::ProvenNoEffect(error)),
                    DecisionValue::Change(change, answer) => Ok(match &result {
                        Ok(()) => {
                            details.spends.land(change.at.stamp);
                            Released::Applied(receipt(Some(change)), answer)
                        }
                        Err(Failure::Rejected(error)) => Released::ProvenNoEffect(error.clone()),
                        Err(Failure::Uncertain(error)) => Released::Indeterminate(error.clone()),
                    }),
                }
            })
            .collect()
    }
    fn one(self, wakes: &mut Vec<worth_signal::Wakes>) -> Result<Released<T>, E> {
        self.resolve(wakes)
            .pop()
            .unwrap_or(Ok(Released::Indeterminate(Error::Poisoned)))
    }
}

// Count each primary row once. Cluster presence mirrors a directory
// placement. Birth counters and expiry entries accompany primary rows.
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
            if let worth_relational::Step::Home {
                writes, effects, ..
            } = step
            {
                Some(
                    writes
                        .iter()
                        .filter(|w| {
                            w.key.cluster() != SystemCluster::LeaseExpiries.id()
                                && w.key.cluster() != SystemCluster::Births.id()
                        })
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
impl Home {
    pub(crate) fn publish_group<Op: GatedOp>(
        &self,
        pass: &GatePass<Op>,
        lanes: &LaneSet,
        group: Vec<Waiting>,
        wakes: &mut Vec<worth_signal::Wakes>,
    ) {
        let mut waiting = group.into_iter();
        let mut held_pins = Vec::new();
        let mut retry_details: Vec<Details> = Vec::new();
        let mut flushed_off_writer = false;
        let fail_all = |waiting: std::vec::IntoIter<Waiting>, error: Error| {
            for caller in waiting {
                caller.finish(CommitOutcome::ProvenNoEffect(error.clone()));
            }
        };
        while !waiting.as_slice().is_empty() {
            let entered = self.enter_writer(pass);
            let mut cut = match entered.and_then(|writer| Cut::new(self, writer, false)) {
                Ok(cut) => cut,
                Err(error) => return fail_all(waiting, error),
            };
            let mut saved = retry_details.drain(..);
            let mut used = 0;
            for caller in waiting.as_mut_slice() {
                let action = &mut caller.action;
                let basis = if used > 0 {
                    Basis::Writer {
                        through: cut.batch.last,
                    }
                } else {
                    cut.basis()
                };
                let decided = if action.fence.admits(self.lifecycle()) {
                    self.prepare(basis.root(&cut.batch.root), lanes, |root, limits| {
                        action.decide(root, limits)
                    })
                } else {
                    Decided::NoEffect(Error::HomeClosed)
                };
                let cost = if let Decided::Ready(prepared) = &decided {
                    let cost = changes(&prepared.staged);
                    if cut.batch.full(
                        self.store().batching(),
                        prepared.log.bytes().len(),
                        used + cost,
                    ) {
                        break;
                    }
                    cost
                } else {
                    0
                };
                let details = saved.next().unwrap_or_else(|| action.details());
                if cut.accept(basis, decided, (), details, Some(action)) {
                    used += cost;
                }
            }
            drop(saved);
            let cut = if flushed_off_writer {
                flushed_off_writer = false;
                cut.batch.attach_pins(std::mem::take(&mut held_pins));
                cut
            } else {
                match cut.flush_blobs_off_writer(pass, &mut held_pins, false) {
                    Ok(Ok(cut)) => cut,
                    Ok(Err(details)) => {
                        flushed_off_writer = true;
                        retry_details = details;
                        continue;
                    }
                    Err(error) => return fail_all(waiting, error),
                }
            };
            for (result, caller) in cut.resolve(wakes).into_iter().zip(waiting.by_ref()) {
                caller.finish(
                    result
                        .map(CommitOutcome::from)
                        .unwrap_or_else(CommitOutcome::ProvenNoEffect),
                );
            }
        }
    }
}
