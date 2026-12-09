//! Evaluating one dirty node against the graph as it stands: verify what it
//! read last time, ask its gate, and recompute only if something it read
//! changed. Evaluation only reads the graph, so the nodes of one wave
//! evaluate independently; [`Graph::apply`](super::apply) then settles each
//! outcome in order.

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
    /// The computation ran, or the memo answered for it.
    Computed {
        value: Option<V>,
        deps: Vec<Dep<K>>,
        memo_hit: bool,
    },
}

/// Why evaluation stopped before deciding.
pub(crate) enum Interrupt {
    /// A node it reads must settle first.
    Blocked(usize),
    Failed(Error),
}

impl<K, V> Graph<K, V>
where
    K: Ord + Clone + Send + Sync,
    V: Clone + PartialEq + Send + Sync,
{
    pub(crate) fn evaluate(&self, node: usize) -> Result<Outcome<K, V>, Interrupt> {
        let slot = &self.nodes[node];
        let Some(derived) = slot.derived() else {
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
            let index = predicate.index();
            if self.marks[index] {
                return Err(Interrupt::Blocked(index));
            }
            let dep = Dep::Node {
                node: index,
                seen: self.nodes[index].stamps.exact,
                tolerant: false,
            };
            if !self.nodes[index].value.as_ref().is_some_and(holds) {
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
            let decision = temporal.decide(slot.timing, changed, self.clock);
            timing = Some((decision.state(), decision.wake()));
            if decision.gate() != Gate::Eligible {
                let deps =
                    changed.then(|| slot.deps.iter().map(|dep| self.reobserved(dep)).collect());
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
    fn verify(&self, deps: &[Dep<K>], exhaustive: bool) -> Result<(bool, u64), Interrupt> {
        let (mut changed, mut range_checks) = (false, 0);
        for dep in deps {
            if matches!(dep, Dep::Range { .. }) {
                range_checks += 1;
            }
            match self.holds(dep) {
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
        derived: &Derived<K, V>,
        gate_dep: Option<Dep<K>>,
    ) -> Result<Verdict<K, V>, Interrupt> {
        if let (Some(recipe), Some(cache), Compute::Fresh(_)) =
            (derived.recipe, &self.cache, &derived.compute)
            && let Some((value, deps)) = cache.lookup(self, recipe)
        {
            let deps = gate_dep.into_iter().chain(deps).collect();
            return Ok(Verdict::Computed {
                value,
                deps,
                memo_hit: true,
            });
        }
        let mut reads = Reads::new(self);
        let result = match &derived.compute {
            Compute::Fresh(compute) => compute(&mut reads),
            Compute::History(compute) => compute(&mut reads, self.nodes[node].value.as_ref()),
        };
        let value = match result {
            Ok(value) => Some(value),
            Err(Pending(Wait::Unavailable)) => None,
            Err(Pending(Wait::Blocked(upstream))) => return Err(Interrupt::Blocked(upstream)),
            Err(Pending(Wait::UnknownNode(missing))) => {
                return Err(Interrupt::Failed(Error::UnknownNode { node: missing }))
            }
            Err(Pending(Wait::UnknownSource(source))) => {
                return Err(Interrupt::Failed(Error::UnknownSource { source }))
            }
        };
        let deps = gate_dep.into_iter().chain(reads.into_deps()).collect();
        Ok(Verdict::Computed {
            value,
            deps,
            memo_hit: false,
        })
    }
}
