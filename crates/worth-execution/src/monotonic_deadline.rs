use std::cmp::Ordering;
use worth_foundational::time::MonotonicInstant;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::MonotonicClock;

/// Memory-only request control. Every retained constraint keeps its clock;
/// independent ancestor budgets remain effective on different timelines.
#[derive(Clone, Debug)]
pub struct MonotonicDeadline(Deadline);

#[derive(Clone, Debug)]
struct ClockDeadline {
    instant: Instant,
    coordinate: Option<MonotonicInstant>,
    clock: MonotonicClock,
}

#[derive(Clone, Debug)]
enum Deadline {
    At(ClockDeadline),
    Many(Arc<[ClockDeadline]>),
}

impl MonotonicClock {
    /// Build a deadline from an exact coordinate on this clock's boot timeline.
    pub fn deadline_at_coordinate(&self, at: MonotonicInstant) -> Option<MonotonicDeadline> {
        Some(MonotonicDeadline(Deadline::At(ClockDeadline {
            instant: self.project(at)?,
            coordinate: Some(at),
            clock: self.clone(),
        })))
    }

    /// Project a civil deadline once. Later checks depend only on the
    /// same monotonic timeline. Failure to sample or represent it is explicit.
    pub fn deadline_at_unix_time(&self, unix_time: Duration) -> Option<MonotonicDeadline> {
        let observed = self.sampler().monotonic();
        let wall = Duration::from_nanos(self.sampler().wall().ok()?.unix_nanos());
        let deadline = observed.checked_add(unix_time.saturating_sub(wall))?;
        self.deadline_at_coordinate(deadline)
    }

    pub fn deadline_at(&self, instant: Instant) -> MonotonicDeadline {
        MonotonicDeadline(Deadline::At(ClockDeadline {
            instant,
            coordinate: self.coordinate(instant),
            clock: self.clone(),
        }))
    }
}

impl ClockDeadline {
    fn remaining(&self) -> Duration {
        self.coordinate
            .and_then(|at| {
                at.checked_duration_since(self.clock.sampler().monotonic())
                    .ok()
            })
            .unwrap_or_default()
    }

    fn at_or_before(&self, other: &Self) -> bool {
        match (self.coordinate, other.coordinate) {
            (None, _) => true,
            (_, None) => false,
            (Some(left), Some(right)) => match left.cmp_same_epoch(right) {
                Ok(order) => order != Ordering::Greater,
                Err(_) => self.remaining().is_zero(),
            },
        }
    }
}

impl MonotonicDeadline {
    fn constraints(&self) -> &[ClockDeadline] {
        match &self.0 {
            Deadline::At(deadline) => std::slice::from_ref(deadline),
            Deadline::Many(deadlines) => deadlines,
        }
    }

    pub fn instant_on(&self, expected: &MonotonicClock) -> Option<Instant> {
        match &self.0 {
            Deadline::At(deadline) if deadline.clock.same_clock(expected) => deadline
                .coordinate
                .and_then(|coordinate| expected.project(coordinate))
                .or(Some(deadline.instant)),
            Deadline::At(_) | Deadline::Many(_) => None,
        }
    }

    /// The exact boot-local deadline for a single matching clock.
    pub fn coordinate_on(&self, expected: &MonotonicClock) -> Option<MonotonicInstant> {
        match &self.0 {
            Deadline::At(deadline) if deadline.clock.same_clock(expected) => deadline.coordinate,
            _ => None,
        }
    }

    /// O(c) observations for c distinct clock owners, with no allocation.
    pub fn is_elapsed(&self) -> bool {
        self.constraints()
            .iter()
            .any(|deadline| deadline.remaining().is_zero())
    }

    /// O(c) observations for c distinct clock owners, with no allocation.
    pub fn remaining(&self) -> Duration {
        self.constraints()
            .iter()
            .map(ClockDeadline::remaining)
            .min()
            .expect("a constructed deadline retains at least one clock")
    }

    /// One minimum per clock bounds observation by distinct owners, even after
    /// repeated capture through both active scopes and lease ancestry.
    /// Same-clock scalar capture is O(1); combining independent owners costs
    /// O(c log c) time and O(c) storage for c distinct retained clocks.
    pub fn meet(self, other: Self) -> Self {
        if let (Deadline::At(left), Deadline::At(right)) = (&self.0, &other.0)
            && left.clock.same_clock(&right.clock)
        {
            return if left.at_or_before(right) {
                self
            } else {
                other
            };
        }
        let mut constraints = BTreeMap::<usize, ClockDeadline>::new();
        for deadline in self.constraints().iter().chain(other.constraints()) {
            match constraints.entry(deadline.clock.identity()) {
                std::collections::btree_map::Entry::Vacant(entry) => {
                    entry.insert(deadline.clone());
                }
                std::collections::btree_map::Entry::Occupied(mut entry) => {
                    if deadline.at_or_before(entry.get()) {
                        entry.insert(deadline.clone());
                    }
                }
            }
        }
        Self(Deadline::Many(constraints.into_values().collect()))
    }

    pub fn meet_optional(left: Option<Self>, right: Option<Self>) -> Option<Self> {
        match (left, right) {
            (Some(left), Some(right)) => Some(left.meet(right)),
            (Some(deadline), None) | (None, Some(deadline)) => Some(deadline),
            (None, None) => None,
        }
    }
}

impl PartialEq for MonotonicDeadline {
    fn eq(&self, other: &Self) -> bool {
        let left = self.constraints();
        let right = other.constraints();
        left.len() == right.len()
            && left.iter().zip(right).all(|(left, right)| {
                left.coordinate == right.coordinate
                    && left.instant == right.instant
                    && left.clock.same_clock(&right.clock)
            })
    }
}
impl Eq for MonotonicDeadline {}

#[cfg(test)]
mod tests;
