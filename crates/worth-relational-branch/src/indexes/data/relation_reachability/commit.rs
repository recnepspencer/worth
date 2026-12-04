//! One commit's edit of a closure, exact or over budget.
//!
//! An exact closure takes the commit's moves incrementally on a copy (the
//! persistent maps share structure). If the final graph fits the declared
//! capacity the copy replaces it; otherwise, and whenever the closure was
//! already over budget, the result is the canonical cold build of the final
//! edges: the exact closure if it fits, or the over-budget state naming the
//! limit that build trips first. Either way the stored value depends only on
//! the final edges and the capacity, and capacity never refuses the commit.
//!
//! The meter sees every closure step's work as it runs, but a pair is
//! reported edited only once the commit's outcome is known: an abandoned
//! incremental attempt reports nothing, and a settle reports every pair whose
//! distance it changed, so readers of a moved range learn it moved.
//!
//! A kept incremental commit reports every pair its steps wrote or removed,
//! including pairs over-deleted and re-derived at the same distance. Listing
//! caches over a path materialization rely on that: an edge change on any
//! product path from a principal touches the principal's row even when the
//! row's content is unchanged. Do not narrow it to net changes.
use super::closure::{ClosureStep, ClosureWork, ReachabilityCapacity, RelationMove, StepObserver};
use super::{
    ClosureKey, ReachabilityClosureStop as Stop, ReachabilityGraph, ReachabilityOverBudget,
};

impl<K: ClosureKey, V: ClosureKey> ReachabilityGraph<K, V> {
    /// Move one relation (see `apply_relations`).
    pub fn apply_relation<E>(
        &mut self,
        relation: K,
        coordinate: Option<(V, V)>,
        capacity: ReachabilityCapacity,
        meter: &mut impl FnMut(ClosureWork<V>) -> Result<(), E>,
    ) -> Result<bool, E> {
        self.apply_relations(&[(relation, coordinate)], capacity, meter, None)
    }

    /// Apply one commit's relation moves. Returns whether the index changed.
    /// Only the meter can stop it.
    pub fn apply_relations<E>(
        &mut self,
        moves: &[RelationMove<K, V>],
        capacity: ReachabilityCapacity,
        meter: &mut impl FnMut(ClosureWork<V>) -> Result<(), E>,
        observe: StepObserver<'_, K, V>,
    ) -> Result<bool, E> {
        if self.over_budget.is_none() {
            let mut next = self.clone();
            let mut edited = Vec::new();
            let mut held = |work: ClosureWork<V>| {
                if let Some(pair) = work.edited {
                    edited.push(pair);
                }
                meter(ClosureWork {
                    edited: None,
                    ..work
                })
            };
            match next.apply_exact(moves, capacity, &mut held, observe) {
                Ok(changed) => {
                    *self = next;
                    for pair in edited {
                        meter(ClosureWork {
                            steps: 0,
                            pair_edits: 0,
                            edited: Some(pair),
                        })?;
                    }
                    return Ok(changed);
                }
                Err(Stop::Metered(stop)) => return Err(stop),
                Err(Stop::DepthExceeded { .. } | Stop::PairsExceeded { .. }) => {}
            }
        }
        let mut edges = self.edges.clone();
        let mut changed = false;
        for &(relation, coordinate) in moves {
            work(meter, 1)?;
            if edges.coordinate(relation) != coordinate {
                changed = true;
                edges.set(relation, coordinate);
            }
        }
        // An over-budget closure whose edges did not move stays as it is: its
        // state is a function of the edges alone.
        if !changed {
            return Ok(false);
        }
        let settled = Self::canonical(edges, capacity, meter)?;
        changed |= settled.over_budget != self.over_budget;
        self.report_moved_pairs(&settled, meter)?;
        *self = settled;
        Ok(changed)
    }

    /// The canonical cold build of `edges`: the exact closure when it fits
    /// `capacity`, else the over-budget state naming the first limit the
    /// build trips.
    pub(super) fn canonical<E>(
        edges: super::ReachabilityEdges<K, V>,
        capacity: ReachabilityCapacity,
        meter: &mut impl FnMut(ClosureWork<V>) -> Result<(), E>,
    ) -> Result<Self, E> {
        let mut built = Self {
            edges: edges.clone(),
            ..Self::default()
        };
        let mut quiet = |work: ClosureWork<V>| {
            meter(ClosureWork {
                edited: None,
                ..work
            })
        };
        let over_budget = match built.rederive_all(capacity, &mut quiet) {
            Ok(()) => return Ok(built),
            Err(Stop::Metered(stop)) => return Err(stop),
            Err(Stop::DepthExceeded { maximum_depth }) => {
                ReachabilityOverBudget::Depth { maximum_depth }
            }
            Err(Stop::PairsExceeded { maximum_pairs }) => {
                ReachabilityOverBudget::Pairs { maximum_pairs }
            }
        };
        Ok(Self {
            edges,
            over_budget: Some(over_budget),
            ..Self::default()
        })
    }

    /// Report every pair whose distance differs between `self` and `next`
    /// (present in one only, or at another distance).
    fn report_moved_pairs<E>(
        &self,
        next: &Self,
        meter: &mut impl FnMut(ClosureWork<V>) -> Result<(), E>,
    ) -> Result<(), E> {
        let mut report = |pair| {
            meter(ClosureWork {
                steps: 1,
                pair_edits: 0,
                edited: Some(pair),
            })
        };
        for (from, to, depth) in self.iter_pairs() {
            if next.distance(from, to) != Some(depth) {
                report((from, to))?;
            }
        }
        for (from, to, depth) in next.iter_pairs() {
            if self.distance(from, to) != Some(depth) {
                report((from, to))?;
            }
        }
        Ok(())
    }

    pub(super) fn observed(
        &self,
        observe: &mut StepObserver<'_, K, V>,
        before: Option<Self>,
        step: ClosureStep<V>,
    ) {
        if let (Some(observe), Some(before)) = (observe.as_mut(), before) {
            observe(step, &before, self);
        }
    }
}

fn work<V, E>(
    meter: &mut impl FnMut(ClosureWork<V>) -> Result<(), E>,
    count: u64,
) -> Result<(), E> {
    meter(ClosureWork {
        steps: count,
        pair_edits: 0,
        edited: None,
    })
}
