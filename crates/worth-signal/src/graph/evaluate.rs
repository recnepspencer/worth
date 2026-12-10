//! Evaluating one dirty node against the graph as it stands: verify what it
//! read last time, ask its gate, and recompute only if something it read
//! changed. Evaluation only reads the graph, so the nodes of one wave
//! evaluate independently; [`Graph::apply`](super::apply) then settles each
//! outcome in order. Every row read happens here, so applying an outcome
//! never touches a store.

use worth_ptree::{CountAndMaxStamp, NodeStore, Stamped};

use crate::graph::dependency::{Dep, Holds};
use crate::graph::memo::{Entry, TierTwoCache};
use crate::graph::node::{Compute, Condition, Derived};
use crate::graph::reads::{Pending, Reads, Wait};
use crate::graph::Graph;
use crate::time::{Gate, TemporalState, Tick};
use crate::Error;

/// What evaluating a node decided. Applying it is a separate, serial step.
pub(crate) struct Outcome<K, V, R> {
    pub(crate) verdict: Verdict<K, V, R>,
    /// The temporal state to keep and the tick to be asked again at.
    pub(crate) timing: Option<(TemporalState, Option<Tick>)>,
    pub(crate) range_checks: u64,
}

pub(crate) enum Verdict<K, V, R> {
    /// Every dependency held: the output stands as it is.
    Clean,
    /// A gate kept the output back. `deps` replaces the recorded reads
    /// when the gate re-observed them.
    Held {
        deps: Option<Vec<Dep<K>>>,
        closed: bool,
    },
    /// The computation ran, or the memo answered for it. `memo` is the
    /// Tier-2 entry a fresh, memoized run records.
    Computed {
        value: Option<V>,
        deps: Vec<Dep<K>>,
        memo_hit: bool,
        memo: Option<Entry<K, V, R>>,
    },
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

impl<K, V, R, N> Graph<K, V, R, N>
where
    K: Ord + Clone + Send + Sync,
    V: Clone + PartialEq + Send + Sync,
    R: Stamped + Clone + PartialEq + Send + Sync,
    N: NodeStore<K, R, CountAndMaxStamp, Handle: Send + Sync, Error: Send> + Clone + Send + Sync,
{
    pub(crate) fn evaluate(&self, node: usize) -> Result<Outcome<K, V, R>, Interrupt<N::Error>> {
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
        let (changed, range_checks) = self.verify(&slot.deps, temporal.is_some())?;
        let must_run = !slot.evaluated || slot.held || changed;
        let mut timing = None;
        if let Some(temporal) = temporal {
            let decision = temporal.decide(slot.timing, changed, self.branch.clock);
            timing = Some((decision.state(), decision.wake()));
            if decision.gate() != Gate::Eligible {
                let deps = match changed {
                    true => Some(
                        slot.deps
                            .iter()
                            .map(|dep| self.reobserved(dep))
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
        let verdict = self.recompute(node, derived, gate_dep)?;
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
        deps: &[Dep<K>],
        exhaustive: bool,
    ) -> Result<(bool, u64), Interrupt<N::Error>> {
        let (mut changed, mut range_checks) = (false, 0);
        for dep in deps {
            if matches!(dep, Dep::Range { .. }) {
                range_checks += 1;
            }
            match self.holds(dep)? {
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

    fn recompute(
        &self,
        node: usize,
        derived: &Derived<K, V, R, N>,
        gate_dep: Option<Dep<K>>,
    ) -> Result<Verdict<K, V, R>, Interrupt<N::Error>> {
        let memoized = match (derived.recipe, &self.branch.cache, &derived.compute) {
            (Some(recipe), Some(cache), Compute::Fresh(_)) => Some((recipe, cache)),
            _ => None,
        };
        if let Some((recipe, cache)) = memoized
            && let Some((value, deps)) = cache.lookup(self, recipe)?
        {
            let deps = gate_dep.into_iter().chain(deps).collect();
            return Ok(Verdict::Computed {
                value,
                deps,
                memo_hit: true,
                memo: None,
            });
        }
        let mut reads = Reads::new(self);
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
        let reads = reads.finish().map_err(Error::SourceRead)?;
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
        // A `When` gate's read is the node's own, not its recipe's: it stays
        // out of the entry, and a node reusing the entry records its own
        // gate in front of it.
        let memo = match memoized {
            Some(_) => TierTwoCache::entry(self, &reads, value.clone())?,
            None => None,
        };
        let deps = gate_dep.into_iter().chain(reads).collect();
        Ok(Verdict::Computed {
            value,
            deps,
            memo_hit: false,
            memo,
        })
    }
}
