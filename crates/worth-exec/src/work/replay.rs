//! A cost tree in preorder. End markers close scopes, ordered levels and
//! their individual children. One flat allocation bounds the entire record,
//! including empty children. Only serially accepted attempts enter it.
use super::{Allowance, ChargedBytes, Error, ExecutionBudget, Usage, Work, WorkLedger};
use crate::kernel;
use std::{cell::RefCell, sync::Arc};

#[derive(Clone, Copy, Debug)]
pub(crate) enum Event {
    Debit(u64, ChargedBytes),
    Checkpoint,
    Loan(MeasuredCost),
    Scope(ExecutionBudget),
    Ordered,
    Child,
    End,
}

/// Immutable cost of a completed computation. Only the executing work can
/// issue it. Keep it with the answer and its dependency evidence.
#[derive(Clone, Debug)]
pub struct CostRecord {
    events: Arc<[Event]>,
    depth: usize,
}

const MAX_EVENTS: usize =
    (64 * 1024 - size_of::<CostRecord>() - 2 * size_of::<usize>()) / size_of::<Event>();
const MAX_DEPTH: usize = 64;

#[derive(Default, Debug)]
struct Tree {
    events: Vec<Event>,
    level: usize,
    depth: usize,
}

#[derive(Default, Debug)]
pub(crate) struct Recorder(RefCell<Option<Tree>>);

impl Recorder {
    pub(super) fn new(active: bool) -> Self {
        Self(RefCell::new(active.then(Tree::default)))
    }

    pub(super) fn active(&self) -> bool {
        self.0.borrow().is_some()
    }

    pub(super) fn push(&self, event: Event) {
        let mut slot = self.0.borrow_mut();
        let Some(tree) = slot.as_mut() else { return };
        if tree.events.len() == MAX_EVENTS {
            *slot = None;
        } else {
            tree.events.push(event);
        }
    }

    pub(crate) fn append(&self, cost: Option<&CostRecord>) {
        let mut slot = self.0.borrow_mut();
        let Some(tree) = slot.as_mut() else { return };
        let Some(cost) = cost.filter(|c| {
            tree.events.len() + c.events.len() <= MAX_EVENTS && tree.level + c.depth <= MAX_DEPTH
        }) else {
            *slot = None;
            return;
        };
        tree.depth = tree.depth.max(tree.level + cost.depth);
        tree.events.extend_from_slice(&cost.events);
    }

    pub(crate) fn open(&self, event: Event) -> Level<'_> {
        self.push(event);
        let mut slot = self.0.borrow_mut();
        if let Some(tree) = slot.as_mut() {
            tree.level += 1;
            tree.depth = tree.depth.max(tree.level);
            if tree.depth > MAX_DEPTH {
                *slot = None;
            }
        }
        Level(self)
    }

    pub(crate) fn child(&self, cost: Option<&CostRecord>) {
        self.push(Event::Child);
        self.append(cost);
        self.push(Event::End);
    }

    pub(super) fn finish(&self) -> Option<CostRecord> {
        let tree = self.0.take()?;
        Some(CostRecord {
            events: tree.events.into(),
            depth: tree.depth,
        })
    }
}

pub(crate) struct Level<'a>(&'a Recorder);

impl Drop for Level<'_> {
    fn drop(&mut self) {
        self.0.push(Event::End);
        if let Some(tree) = self.0 .0.borrow_mut().as_mut() {
            tree.level -= 1;
        }
    }
}

impl Work {
    /// Run on this ledger. Refused, stopped or oversized runs are ineligible
    /// for reuse. Recording is optional and never changes the run's result.
    pub fn record_cost<R>(&self, run: impl FnOnce() -> R) -> (R, Option<CostRecord>) {
        let parent = self.events.0.replace(Some(Tree::default()));
        // A caught unwind must never leave a partial recording in an
        // enclosing scope, even if the caller resumes charging.
        struct Capture<'a>(&'a Recorder);
        impl Drop for Capture<'_> {
            fn drop(&mut self) {
                self.0 .0.take();
            }
        }
        let capture = Capture(&self.events);
        let answer = run();
        let record = self
            .events
            .finish()
            .filter(|_| !self.refused() && !self.is_cancelled() && self.check_stop().is_ok());
        drop(capture);
        self.events.0.replace(parent);
        self.events.append(record.as_ref());
        (answer, record)
    }

    /// Adopt only after validating the entire cost against the current
    /// prefix. A miss spends nothing and the owner runs the callback here.
    pub fn replay_cost(&self, cost: &CostRecord) -> Result<bool, Error> {
        self.observe_stop()?;
        let left = self.remaining();
        let mut prefix = MeasuredCost::default();
        if !prefix.walk(&mut cost.events.iter(), left.balance(), self)? || !prefix.holds_under(left)
        {
            return Ok(false);
        }
        self.observe_stop()?;
        let held = self.ledger();
        self.record_demand(held, prefix.peak);
        self.ledger.set(held.then(prefix.spent));
        self.events.append(Some(cost));
        Ok(true)
    }
}

/// The complete cost of an accepted piece. The ledger is charged once,
/// while its peak demand must fit the balance before that charge.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct MeasuredCost {
    pub(super) spent: WorkLedger,
    pub(super) peak: WorkLedger,
}

impl MeasuredCost {
    /// Restore a measured cost, rejecting impossible spans or peak demands.
    pub fn from_recorded(spent: Usage, span: u64, peak: Usage) -> Result<Self, Error> {
        if spent.units > peak.units || spent.bytes > peak.bytes {
            return Err(Error::InvalidReading);
        }
        Ok(Self {
            spent: WorkLedger::recorded(spent.units, span, spent.bytes)?,
            peak: WorkLedger::default().plus(peak.units, peak.bytes),
        })
    }

    /// Units, parallel span and charged bytes.
    pub fn spent(self) -> WorkLedger {
        self.spent
    }

    /// Peak cumulative units and bytes required for admission.
    pub fn peak(self) -> Usage {
        Usage {
            units: self.peak.work_units(),
            bytes: self.peak.charged_bytes(),
        }
    }

    pub(super) fn holds_under(&self, allowance: Allowance) -> bool {
        allowance.admits(self.peak)
    }

    fn extend(&mut self, child: Self, budget: ExecutionBudget, longest: &mut u64) -> bool {
        let (units, work_ok) = kernel::adopt_peak(
            budget.work_units(),
            self.peak.work_units(),
            self.spent.work_units(),
            child.peak.work_units(),
        );
        let (bytes, bytes_ok) = kernel::adopt_peak(
            budget.charged_bytes().map(ChargedBytes::get),
            self.peak.charged_bytes().get(),
            self.spent.charged_bytes().get(),
            child.peak.charged_bytes().get(),
        );
        self.peak = WorkLedger::default().plus(units, ChargedBytes::new(bytes));
        self.spent = self.spent.add_piece(child.spent, longest);
        work_ok && bytes_ok
    }

    fn walk(
        &mut self,
        events: &mut std::slice::Iter<'_, Event>,
        budget: ExecutionBudget,
        work: &Work,
    ) -> Result<bool, Error> {
        let mut longest = 0;
        while let Some(&event) = events.next() {
            let mut piece = Self::default();
            match event {
                Event::End => return Ok(true),
                Event::Checkpoint => {
                    work.observe_stop()?;
                    continue;
                }
                Event::Debit(units, bytes) => {
                    piece.spent = piece.spent.plus(units, bytes);
                    piece.peak = piece.spent;
                }
                Event::Loan(cost) => piece = cost,
                Event::Scope(_) | Event::Ordered | Event::Child => {
                    let mut left = budget.after(self.spent);
                    if let Event::Scope(limit) = event {
                        left = left.narrow(limit);
                    }
                    if !piece.walk(events, left, work)? {
                        return Ok(false);
                    }
                }
            }
            let mut serial = 0;
            let span = if matches!(event, Event::Child) {
                &mut longest
            } else {
                &mut serial
            };
            if !self.extend(piece, budget, span) {
                return Ok(false);
            }
        }
        Ok(true)
    }
}
