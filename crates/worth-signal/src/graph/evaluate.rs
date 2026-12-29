//! Evaluating one dirty node against the graph as it stands: verify what it
//! read last time, ask its gate, and recompute only if something it read
//! changed. Evaluation only reads the graph, so the nodes of one wave
//! evaluate independently; [`Graph::apply`](super::apply) then settles each
//! outcome in order. Every row read happens here, so applying an outcome
//! never touches a store.

use super::recorded::Recorded;
use super::wave::{Lend, Wave};
use super::Serving;
use crate::graph::bounds::{GraphKey, GraphRow, GraphStore, GraphValue};
use crate::graph::dependency::{Dep, Holds};
use crate::graph::node::{Compute, Timing};
use crate::graph::reads::{Pending, Reads, Wait};
use crate::graph::source::SourceId;
use crate::graph::Graph;
use crate::time::{Gate, Temporal, TemporalState, Tick};
use crate::{Error, StoreFault};
use worth_exec::Work;
use worth_ptree::RegionLaw;

/// What evaluating a node decided. Applying it is a separate, serial step.
pub(crate) struct Outcome<K, V, G: RegionLaw> {
    pub(crate) verdict: Verdict<K, V, G>,
    /// The temporal state to keep and the tick to be asked again at.
    pub(crate) timing: Option<(TemporalState, Option<Tick>)>,
    pub(crate) range_checks: u64,
}

pub(crate) enum Verdict<K, V, G: RegionLaw> {
    /// Every dependency held: the output stands as it is.
    Clean(Option<Recorded<K, G>>),
    /// A gate kept the output back. `deps` replaces the recorded reads
    /// when the gate re-observed them.
    Held {
        deps: Option<Recorded<K, G>>,
        hold: Hold,
    },
    /// The computation ran.
    Computed {
        value: Option<V>,
        deps: Recorded<K, G>,
        refresh: bool,
        inherited_hold: bool,
    },
}

pub(crate) enum Hold {
    /// Predicate or boundary unavailable. Forget the entire request.
    Closed,
    /// Body unavailable.
    Withdraw,
    /// New candidate. Preserve the supersession and stale policies.
    Defer,
    /// A held input can be displayed but cannot advance history.
    Inherited,
    /// No new candidate on this clock or predicate observation.
    Unchanged,
}

#[derive(Default)]
pub(super) struct Verification {
    pub(super) changed: bool,
    predicate_changed: bool,
    pub(super) range_checks: u64,
}

/// Why evaluation stopped before deciding.
pub(crate) enum Interrupt<E> {
    /// A node it reads must settle first.
    Blocked(usize),
    Failed(StoreFault<E>),
}

impl<E> From<StoreFault<E>> for Interrupt<E> {
    fn from(error: StoreFault<E>) -> Self {
        Self::Failed(error)
    }
}

impl<E> From<Error> for Interrupt<E> {
    fn from(error: Error) -> Self {
        Self::Failed(StoreFault::Domain(error))
    }
}

impl<K: GraphKey, V: GraphValue, R: GraphRow, N: GraphStore<K, R>, G: RegionLaw>
    Graph<K, V, R, N, G>
{
    pub(super) fn evaluate<'g>(
        &'g self,
        node: usize,
        under: (Option<&Wave<'g, K, R>>, &Work),
    ) -> Result<Outcome<K, V, G>, Interrupt<N::Error>> {
        self.evaluate_with(node, under, |compute, reads| compute(reads))
    }

    pub(super) fn evaluate_with<'g>(
        &'g self,
        node: usize,
        (wave, work): (Option<&Wave<'g, K, R>>, &Work),
        fresh: impl FnOnce(
            &super::node::FreshFn<K, V, R, N, G>,
            &mut Reads<'_, K, V, R, N, G>,
        ) -> Result<V, Pending>,
    ) -> Result<Outcome<K, V, G>, Interrupt<N::Error>> {
        let slot = self
            .branch
            .slots
            .get(node)
            .ok_or_else(|| Error::UnknownNode {
                node: self.id(node),
            })?;
        let Some(derived) = self.schema.derived(node) else {
            return Ok(Outcome {
                verdict: Verdict::Clean(None),
                timing: None,
                range_checks: 0,
            });
        };
        // The declaration determines the exact prefix: predicate, then
        // dynamic boundary, then the evaluator's own ordered reads.
        let lend = wave.map(|wave| {
            move |at, source: SourceId, key: &K, physical: Option<&K>| {
                let Some(physical) = physical else {
                    return wave.get(at, source.index(), key);
                };
                let state = self.branch.sources.get(source.index())?;
                wave.sample(at, source.index(), key, physical, state)
            }
        });
        let lend = lend.as_ref().map(|lend| -> &Lend<'_, K, R> { lend });
        let mut reads = Reads::new(
            (self, self.id(node)),
            &slot.deps,
            derived.asynchronous.is_some(),
            (lend, wave.and_then(|wave| wave.speculation)),
            work,
        );
        let predicate = match derived.predicate {
            Some((id, holds)) => operand(&mut reads, id)?.is_some_and(holds),
            None => true,
        };
        let temporal = match (predicate, derived.temporal) {
            (false, _) => None,
            (true, Some(Timing::At(id, extract))) => {
                operand(&mut reads, id)?.map(|v| Temporal::AtOrAfter(extract(v)))
            }
            (true, Some(Timing::Fixed(policy))) => Some(policy),
            (true, None) => None,
        };
        if !predicate || (derived.temporal.is_some() && temporal.is_none()) {
            return Ok(Outcome {
                verdict: Verdict::Held {
                    deps: Some(reads.finish()?),
                    hold: Hold::Closed,
                },
                timing: derived.temporal.map(|_| (TemporalState::default(), None)),
                range_checks: 0,
            });
        }

        let Verification {
            changed,
            predicate_changed,
            range_checks,
        } = if !slot.evaluated || slot.recompute {
            Verification {
                changed: true,
                ..Verification::default()
            }
        } else {
            self.verify(node, &slot.deps, wave)?
        };
        let mut timing = None;
        let mut refresh = false;
        let mut deferred = false;
        if let Some(policy) = temporal {
            let decision = policy.decide(slot.timing(), changed, self.branch.clock);
            if decision.overflowed() {
                return Err(Error::TimeOverflow.into());
            }
            timing = Some((decision.state(), decision.wake()));
            deferred = decision.gate() != Gate::Eligible;
            refresh = matches!(policy, Temporal::Interval { .. } | Temporal::StaleAfter(_));
            if deferred && !changed {
                return Ok(Outcome {
                    verdict: Verdict::Held {
                        deps: predicate_changed.then(|| reads.retain_suffix(&slot.deps)),
                        hold: Hold::Unchanged,
                    },
                    timing,
                    range_checks,
                });
            }
        } else if !changed {
            return Ok(Outcome {
                verdict: Verdict::Clean(predicate_changed.then(|| reads.retain_suffix(&slot.deps))),
                timing,
                range_checks,
            });
        }

        // Even before the first publication, observe the candidate's reads.
        // A later change can then restart debounce or replace the selected path.
        let result = match &derived.compute {
            Compute::Fresh(compute) => fresh(compute.as_ref(), &mut reads),
            Compute::History(compute) => compute(
                &mut reads,
                slot.value
                    .as_ref()
                    .or_else(|| slot.prior().map(AsRef::as_ref)),
            ),
        };
        // A failed row read or a refused charge refuses the evaluation,
        // whatever the computation made of it.
        let inherited_hold = reads.inherited_hold;
        let deps = reads.finish()?;
        let value = resolve(result)?;
        let verdict = if deferred {
            Verdict::Held {
                deps: Some(deps),
                hold: if value.is_none() {
                    Hold::Withdraw
                } else {
                    Hold::Defer
                },
            }
        } else if inherited_hold && matches!(derived.compute, Compute::History(_)) {
            Verdict::Held {
                deps: Some(deps),
                hold: Hold::Inherited,
            }
        } else {
            Verdict::Computed {
                value,
                deps,
                refresh,
                inherited_hold,
            }
        };
        Ok(Outcome {
            verdict,
            timing,
            range_checks,
        })
    }

    pub(super) fn verify(
        &self,
        node: usize,
        deps: &Recorded<K, G>,
        wave: Option<&Wave<'_, K, R>>,
    ) -> Result<Verification, Interrupt<N::Error>> {
        let mut result = Verification::default();
        for (at, dep) in deps.observed().enumerate() {
            if matches!(*dep, Dep::Range { .. }) {
                result.range_checks += 1;
            }
            match self.holds(&dep, wave, at)? {
                Holds::Yes => {}
                Holds::No if at == 0 && self.read_role(node, at) == super::ReadRole::Predicate => {
                    result.predicate_changed = true;
                }
                Holds::No => {
                    result.changed = true;
                    break;
                }
                Holds::After(upstream) => return Err(Interrupt::Blocked(upstream)),
            }
        }
        Ok(result)
    }
}

fn operand<'a, K: GraphKey, V: GraphValue, R: GraphRow, N: GraphStore<K, R>, G: RegionLaw>(
    reads: &mut Reads<'a, K, V, R, N, G>,
    id: super::NodeId,
) -> Result<Option<&'a V>, Interrupt<N::Error>> {
    Ok(match resolve(reads.serving(id))? {
        Some(Serving::Ready(value)) => Some(value),
        _ => None,
    })
}

fn resolve<V, E>(result: Result<V, Pending>) -> Result<Option<V>, Interrupt<E>> {
    Ok(match result {
        Ok(value) => Some(value),
        Err(Pending(Wait::Unavailable | Wait::SourceRead)) => None,
        Err(Pending(Wait::Blocked(upstream))) => return Err(Interrupt::Blocked(upstream)),
        Err(Pending(Wait::UnknownNode(node))) => return Err(Error::UnknownNode { node }.into()),
        Err(Pending(Wait::UnknownSource(source))) => {
            return Err(Error::UnknownSource { source }.into())
        }
    })
}
