//! Evaluating one dirty node against the graph as it stands: verify what it
//! read last time, ask its gate, and recompute only if something it read
//! changed. Evaluation only reads the graph, so the nodes of one wave
//! evaluate independently; [`Graph::apply`](super::apply) then settles each
//! outcome in order. Every row read happens here, so applying an outcome
//! never touches a store.

use super::recorded::Recorded;
use super::wave::Wave;
use crate::graph::bounds::{GraphKey, GraphRow, GraphStore, GraphValue};
use crate::graph::dependency::{Dep, Holds};
use crate::graph::node::{Compute, Condition, Derived};
use crate::graph::reads::{Pending, Reads, Wait};
use crate::graph::Graph;
use crate::time::{Gate, TemporalState, Tick};
use crate::Error;

/// What evaluating a node decided. Applying it is a separate, serial step.
pub(crate) struct Outcome<K, V> {
    pub(crate) verdict: Verdict<K, V>,
    /// The temporal state to keep and the tick to be asked again at.
    pub(crate) timing: Option<(TemporalState, Option<Tick>)>,
    pub(crate) range_checks: u64,
}

pub(crate) enum Verdict<K, V> {
    /// Every dependency held: the output stands as it is.
    Clean,
    /// A gate kept the output back. `deps` replaces the recorded reads
    /// when the gate re-observed them.
    Held {
        deps: Option<Vec<Dep<K>>>,
        closed: bool,
    },
    /// The computation ran.
    Computed { value: Option<V>, deps: Recorded<K> },
}

/// Why evaluation stopped before deciding.
pub(crate) enum Interrupt<E> {
    /// A node it reads must settle first.
    Blocked(usize),
    Failed(Error<E>),
}

impl<E> From<Error<E>> for Interrupt<E> {
    fn from(error: Error<E>) -> Self {
        Self::Failed(error)
    }
}

impl<K: GraphKey, V: GraphValue, R: GraphRow, N: GraphStore<K, R>> Graph<K, V, R, N> {
    pub(super) fn evaluate<'g>(
        &'g self,
        node: usize,
        wave: Option<&'g Wave<'g, K, R>>,
    ) -> Result<Outcome<K, V>, Interrupt<N::Error>> {
        let slot = self
            .branch
            .slots
            .get(node)
            .ok_or_else(|| Error::UnknownNode {
                node: self.id(node),
            })?;
        let Some(derived) = self.schema.derived(node) else {
            return Ok(Outcome {
                verdict: Verdict::Clean,
                timing: None,
                range_checks: 0,
            });
        };
        let mut gate_dep = None;
        if let Some(Condition::When {
            node: predicate,
            holds,
        }) = derived.condition
        {
            self.check(predicate)?;
            let index = predicate.index();
            if self.branch.marks[index] {
                return Err(Interrupt::Blocked(index));
            }
            let dep = Dep::Node {
                node: index,
                seen: self.change_stamp(index, false),
                tolerant: false,
            };
            // `check` found the predicate's slot; a missing one would read
            // as a closed gate.
            let predicate_value = self
                .branch
                .slots
                .get(index)
                .and_then(|slot| slot.value.as_ref());
            if !predicate_value.is_some_and(holds) {
                let verdict = Verdict::Held {
                    deps: Some(vec![dep]),
                    closed: true,
                };
                return Ok(Outcome {
                    verdict,
                    timing: None,
                    range_checks: 0,
                });
            }
            gate_dep = Some(dep);
        }
        let temporal = match derived.condition {
            Some(Condition::Temporal(temporal)) => Some(temporal),
            _ => None,
        };
        let (changed, range_checks) = self.verify(&slot.deps, temporal.is_some(), wave)?;
        let must_run = !slot.evaluated || slot.held || slot.recompute || changed;
        let mut timing = None;
        if let Some(temporal) = temporal {
            // Reads invalidated after the node ran (a producer took over a
            // key it read, an upstream changed without its stamp moving, an
            // upstream was removed) are a change for its gate, once: the
            // gate absorbing it clears `recompute`. A node never evaluated
            // registers as pending once; asking again while it is pending
            // would restart a debounce for ever.
            let changed = changed
                || slot.recompute
                || (!slot.evaluated && slot.timing().pending_since().is_none());
            let decision = temporal.decide(slot.timing(), changed, self.branch.clock);
            timing = Some((decision.state(), decision.wake()));
            if decision.gate() != Gate::Eligible {
                let deps = match changed {
                    true => Some(
                        slot.deps
                            .observed()
                            .map(|dep| self.reobserved(&dep))
                            .collect::<Result<_, _>>()?,
                    ),
                    false => None,
                };
                let verdict = Verdict::Held {
                    deps,
                    closed: false,
                };
                return Ok(Outcome {
                    verdict,
                    timing,
                    range_checks,
                });
            }
        } else if !must_run {
            return Ok(Outcome {
                verdict: Verdict::Clean,
                timing,
                range_checks,
            });
        }
        let verdict = self.recompute(node, derived, gate_dep, &slot.deps, wave)?;
        Ok(Outcome {
            verdict,
            timing,
            range_checks,
        })
    }

    /// Whether any recorded read changed, and how many range summaries were
    /// consulted. Stops at the first change unless every read must be
    /// settled, as a gate re-observing them needs.
    fn verify(
        &self,
        deps: &Recorded<K>,
        exhaustive: bool,
        wave: Option<&Wave<'_, K, R>>,
    ) -> Result<(bool, u64), Interrupt<N::Error>> {
        let (mut changed, mut range_checks) = (false, 0);
        for (at, dep) in deps.observed().enumerate() {
            if matches!(*dep, Dep::Range { .. }) {
                range_checks += 1;
            }
            match self.holds(&dep, wave, at)? {
                Holds::Yes => {}
                Holds::No => {
                    changed = true;
                    if !exhaustive {
                        break;
                    }
                }
                Holds::After(upstream) => return Err(Interrupt::Blocked(upstream)),
            }
        }
        Ok((changed, range_checks))
    }

    fn recompute<'g>(
        &'g self,
        node: usize,
        derived: &Derived<K, V, R, N>,
        gate_dep: Option<Dep<K>>,
        previous: &'g Recorded<K>,
        wave: Option<&'g Wave<'g, K, R>>,
    ) -> Result<Verdict<K, V>, Interrupt<N::Error>> {
        let mut reads = Reads::new(self, previous, wave, gate_dep);
        let result = match &derived.compute {
            Compute::Fresh(compute) => compute(&mut reads),
            Compute::History(compute) => {
                // `evaluate` found the slot; a missing one would mean no
                // history.
                let previous = self
                    .branch
                    .slots
                    .get(node)
                    .and_then(|slot| slot.value.as_ref());
                compute(&mut reads, previous)
            }
        };
        // A failed row read refuses the evaluation, whatever the
        // computation made of the `Pending` it was handed.
        let deps = reads.finish().map_err(Error::SourceRead)?;
        let value = match result {
            Ok(value) => Some(value),
            Err(Pending(Wait::Unavailable)) => None,
            // Every row read of this evaluation answered, so this `Pending`
            // was kept from another evaluation: it stands for no output.
            Err(Pending(Wait::SourceRead)) => None,
            Err(Pending(Wait::Blocked(upstream))) => return Err(Interrupt::Blocked(upstream)),
            Err(Pending(Wait::UnknownNode(missing))) => {
                return Err(Interrupt::Failed(Error::UnknownNode { node: missing }))
            }
            Err(Pending(Wait::UnknownSource(source))) => {
                return Err(Interrupt::Failed(Error::UnknownSource { source }))
            }
        };
        Ok(Verdict::Computed { value, deps })
    }
}
