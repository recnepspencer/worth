//! The semantic evaluation meter and its versioned cost contract.
//!
//! One work unit is charged per evaluated program node, per loop iteration,
//! per started 8-byte word inspected, compared, or copied, and per 64-bit
//! limb a bus operation processes. Charges are checked before the work they
//! pay for, so a denial happens before a limit would be exceeded. A slice
//! quantum bounds the work between suspension points: a step that does not
//! fit the rest of a slice waits for the next one, and a fresh slice always
//! admits its first step, which never exceeds [`MAX_SLICE_QUANTUM`]. Charges
//! never depend on where a slice ends.
//!
//! Scratch is charged for every allocation and never credited back, so the
//! peak-scratch ceiling bounds everything an evaluation allocates. That is a
//! deterministic upper bound on peak scratch: it cannot depend on when a host
//! frees memory, and an evaluation it admits never holds more at once.

use std::task::Poll;

use crate::error::{Error, ExpressionResult, Resource};
use crate::profile::ExpressionProfile;

/// The largest slice quantum, in semantic work units.
pub const MAX_SLICE_QUANTUM: u64 = 4_096;

/// The cost contract version bound into evaluation results.
pub(crate) const COST_CONTRACT: &str = "worth-expression-cost-v1";

/// One logically metered resource.
#[derive(Debug, Clone, Copy)]
enum Lane {
    Work,
    Visited,
    Input,
    Output,
    Scratch,
    Retained,
}

impl Lane {
    const ALL: [Self; 6] = [
        Self::Work,
        Self::Visited,
        Self::Input,
        Self::Output,
        Self::Scratch,
        Self::Retained,
    ];

    fn resource(self) -> Resource {
        match self {
            Self::Work => Resource::SemanticWork,
            Self::Visited => Resource::VisitedElements,
            Self::Input => Resource::InputBytes,
            Self::Output => Resource::OutputBytes,
            Self::Scratch => Resource::ScratchBytes,
            Self::Retained => Resource::RetainedConsumptionBytes,
        }
    }

    /// The lane metering `resource`; `None` for resources other phases
    /// meter.
    fn of(resource: Resource) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|lane| lane.resource() == resource)
    }
}

/// One amount per lane.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
struct Ledger {
    work: u64,
    visited: u64,
    input: u64,
    output: u64,
    scratch: u64,
    retained: u64,
}

impl Ledger {
    fn from_lanes(amount: impl Fn(Lane) -> u64) -> Self {
        Self {
            work: amount(Lane::Work),
            visited: amount(Lane::Visited),
            input: amount(Lane::Input),
            output: amount(Lane::Output),
            scratch: amount(Lane::Scratch),
            retained: amount(Lane::Retained),
        }
    }

    fn get(&self, lane: Lane) -> u64 {
        match lane {
            Lane::Work => self.work,
            Lane::Visited => self.visited,
            Lane::Input => self.input,
            Lane::Output => self.output,
            Lane::Scratch => self.scratch,
            Lane::Retained => self.retained,
        }
    }

    fn slot(&mut self, lane: Lane) -> &mut u64 {
        match lane {
            Lane::Work => &mut self.work,
            Lane::Visited => &mut self.visited,
            Lane::Input => &mut self.input,
            Lane::Output => &mut self.output,
            Lane::Scratch => &mut self.scratch,
            Lane::Retained => &mut self.retained,
        }
    }
}

/// Logical and physical cost of one evaluation, cumulative across slices.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct ExpressionCost {
    logical: Ledger,
    reads: u64,
    calls: u64,
    comparisons: u64,
    allocations: u64,
    copied_bytes: u64,
    slices: u64,
}

impl ExpressionCost {
    /// Logical use of `resource`; zero for resources evaluation does not meter.
    pub fn used(&self, resource: Resource) -> u64 {
        Lane::of(resource).map_or(0, |lane| self.logical.get(lane))
    }

    /// Operand, field, local, and element reads.
    pub fn reads(&self) -> u64 {
        self.reads
    }

    /// Installed function calls executed.
    pub fn calls(&self) -> u64 {
        self.calls
    }

    /// Value comparisons started.
    pub fn comparisons(&self) -> u64 {
        self.comparisons
    }

    /// Values allocated. Allocated bytes are charged as scratch and never
    /// credited back, which bounds peak scratch from above.
    pub fn allocations(&self) -> u64 {
        self.allocations
    }

    /// String and Bytes bytes copied into new values.
    pub fn copied_bytes(&self) -> u64 {
        self.copied_bytes
    }

    /// Slices the evaluation ran in, including the final one.
    pub fn slices(&self) -> u64 {
        self.slices
    }
}

#[derive(Debug, Clone)]
pub(crate) struct EvaluationMeter {
    limits: Ledger,
    cost: ExpressionCost,
    /// Work units left in the current slice.
    slice: u64,
    /// Whether the current slice has admitted no step yet.
    fresh: bool,
}

impl EvaluationMeter {
    pub(crate) fn new(profile: &ExpressionProfile) -> Self {
        Self {
            limits: Ledger::from_lanes(|lane| profile.limit(lane.resource())),
            cost: ExpressionCost::default(),
            slice: 0,
            fresh: false,
        }
    }

    /// Opens a slice of at most `quantum` units, clamped to `1..=MAX`.
    pub(crate) fn open_slice(&mut self, quantum: u64) {
        self.slice = quantum.clamp(1, MAX_SLICE_QUANTUM);
        self.fresh = true;
        self.cost.slices += 1;
    }

    pub(crate) fn cost(&self) -> ExpressionCost {
        self.cost
    }

    fn charge(&mut self, lane: Lane, units: u64) -> ExpressionResult<()> {
        let limit = self.limits.get(lane);
        let slot = self.cost.logical.slot(lane);
        match slot.checked_add(units) {
            Some(used) if used <= limit => {
                *slot = used;
                Ok(())
            }
            _ => Err(Error::resource(lane.resource(), limit)),
        }
    }

    /// Charges `units` of atomic work, or asks to yield when the rest of the
    /// slice cannot pay for it.
    pub(crate) fn work(&mut self, units: u64) -> ExpressionResult<Poll<()>> {
        debug_assert!(units <= MAX_SLICE_QUANTUM, "atomic steps fit a slice");
        if units > self.slice && !self.fresh {
            return Ok(Poll::Pending);
        }
        self.charge(Lane::Work, units)?;
        self.slice = self.slice.saturating_sub(units);
        self.fresh = false;
        Ok(Poll::Ready(()))
    }

    /// Pays `owed` units across as many slices as it takes, for a pass whose
    /// cost is known before it starts. The whole charge is checked against the
    /// limit first, so a denial never depends on where slices end.
    pub(crate) fn prepay(&mut self, owed: &mut u64) -> ExpressionResult<Poll<()>> {
        let limit = self.limits.get(Lane::Work);
        if self.cost.logical.get(Lane::Work).saturating_add(*owed) > limit {
            return Err(Error::resource(Resource::SemanticWork, limit));
        }
        while *owed > 0 {
            let units = (*owed).min(self.slice.max(1)).min(MAX_SLICE_QUANTUM);
            if self.work(units)?.is_pending() {
                return Ok(Poll::Pending);
            }
            *owed -= units;
        }
        Ok(Poll::Ready(()))
    }

    pub(crate) fn visit(&mut self, elements: u64) -> ExpressionResult<()> {
        self.charge(Lane::Visited, elements)
    }

    pub(crate) fn input(&mut self, bytes: u64) -> ExpressionResult<()> {
        self.charge(Lane::Input, bytes)
    }

    pub(crate) fn output(&mut self, bytes: u64) -> ExpressionResult<()> {
        self.charge(Lane::Output, bytes)
    }

    /// Charges an allocation of `bytes` before it is made.
    pub(crate) fn allocate(&mut self, bytes: u64) -> ExpressionResult<()> {
        self.charge(Lane::Scratch, bytes)?;
        self.cost.allocations += 1;
        Ok(())
    }

    /// Charges scratch that grows an allocation already counted.
    pub(crate) fn scratch(&mut self, bytes: u64) -> ExpressionResult<()> {
        self.charge(Lane::Scratch, bytes)
    }

    pub(crate) fn retain(&mut self, bytes: u64) -> ExpressionResult<()> {
        self.charge(Lane::Retained, bytes)
    }

    pub(crate) fn read(&mut self) {
        self.cost.reads += 1;
    }

    pub(crate) fn copied(&mut self, bytes: u64) {
        self.cost.copied_bytes += bytes;
    }

    pub(crate) fn call(&mut self) {
        self.cost.calls += 1;
    }

    pub(crate) fn compare(&mut self) {
        self.cost.comparisons += 1;
    }
}
