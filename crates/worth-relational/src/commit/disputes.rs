//! Bind a producer's unordered pair to the two contributing heads. Only
//! final settled answers count, including those adopted from a rehearsal.
//! An authored decision is admitted like any other merge write.
use super::{settle::Settlement, settle_unsealed, Tx};
use crate::derived::{signal, DerivedState, Target};
use crate::git::{DerivedChoice, Resolutions};
use crate::rows::{DerivedDispute, Edge};
use crate::schema::{AttemptScope, Emissions, Fault, Produced, ProducerFailure};
use crate::Error;
use std::sync::Arc;
use worth_exec::{ExecutionRequestPolicy, Work};
use worth_id::{BranchId, CommitId, EntityId, SchemaAspectId};

/// The output and endpoints needed to disclose a dispute before assigning sides.
pub(crate) struct DisputePair {
    pub(crate) subject: EntityId,
    pub(crate) output: SchemaAspectId,
    pub(crate) relation: u32,
    pub(crate) rows: [EntityId; 2],
}

#[derive(Default)]
pub(super) struct Disputes {
    pub(super) reviewable: Vec<DerivedDispute>,
    pub(super) unreadable: Vec<(DisputePair, Arc<worth_store::Error>)>,
    pub(super) blocked: Vec<DisputePair>,
}

impl DerivedDispute {
    pub fn subject(&self) -> EntityId {
        self.subject
    }

    /// Forward and reverse, in the order bound into the review key.
    pub fn directions(&self) -> [DerivedChoice; 2] {
        use DerivedChoice::{
            FirstBeforeSecond, SecondBeforeFirst, SourceBeforeTarget, TargetBeforeSource,
        };
        if self.by_endpoint {
            [FirstBeforeSecond, SecondBeforeFirst]
        } else {
            [TargetBeforeSource, SourceBeforeTarget]
        }
    }

    pub fn alternative(&self, choice: DerivedChoice) -> Option<Edge> {
        self.directions()
            .contains(&choice)
            .then(|| self.edge(choice))
    }

    pub(crate) fn edge(&self, choice: DerivedChoice) -> Edge {
        let [first, second] = self.rows;
        let (from, to) = if choice.reversed() {
            (second, first)
        } else {
            (first, second)
        };
        Edge {
            kind: self.relation,
            from,
            to,
        }
    }
}

fn answer(state: &DerivedState, target: Target) -> Result<Option<&Produced>, Error> {
    let Some(node) = state.node_of(target) else {
        return Ok(None);
    };
    state.graph.peek(node).map_err(signal)
}

type InputAnswer = Result<Option<Emissions>, Arc<worth_store::Error>>;

/// Usually each input is a paged head. A replay can name an older second
/// parent. Settle that immutable revision once, only if we need its answers.
fn input_answers(
    tx: &Tx,
    work: &Work,
    branch: BranchId,
    head: CommitId,
) -> impl FnMut(Target) -> Result<InputAnswer, Error> {
    let kept = tx
        .base
        .derived
        .entry(branch)
        .filter(|entry| entry.head() == head);
    let mut history = None;
    move |target| {
        if let Some(entry) = kept {
            return entry.emissions(target).map(Ok);
        }
        let state = match &history {
            Some(state) => state,
            None => {
                let snapshot = &tx.base.commit(head)?.snapshot;
                let rows = &snapshot.rows;
                let mut state = DerivedState::rebuilt(&tx.schema, rows)?;
                state.settle_history(&tx.schema, rows, &snapshot.indexes, work)?;
                history.insert(state)
            }
        };
        Ok(match answer(state, target)? {
            Some(Ok((_, emitted))) => Ok(Some(emitted.clone())),
            Some(Err(ProducerFailure {
                fault: Fault::Store(fault),
                ..
            })) => Err(fault.clone()),
            _ => Ok(None),
        })
    }
}

enum Origin {
    TargetOnly,
    SourceOnly,
    Shared,
    Neither,
}

impl Settlement {
    pub(super) fn disputes(&self, tx: &Tx, work: &Work) -> Result<Disputes, Error> {
        let Some(from) = tx.advancing.merge_source else {
            return Ok(Disputes::default());
        };
        let source = tx.base.commit(from)?;
        let mut ours = input_answers(tx, work, tx.branch, tx.reference.head);
        let mut theirs = input_answers(tx, work, source.branch, from);
        let head = tx.rows.base();
        let incoming = &source.snapshot.rows;
        use Origin::{Neither, Shared, SourceOnly, TargetOnly};
        let origin = |row| -> Result<_, Error> {
            Ok(match (head.placement(row)?, incoming.placement(row)?) {
                (Some(_), None) => TargetOnly,
                (None, Some(_)) => SourceOnly,
                (Some(_), Some(_)) => Shared,
                (None, None) => Neither,
            })
        };
        let mut disputes = Disputes::default();
        for &target in &self.targets {
            // Materialization already refused visible failures. A skipped
            // preview output contributes no candidate disputes.
            let Some(Ok((_, emitted))) = answer(&self.state, target)? else {
                continue;
            };
            let Some(pairs) = emitted.disputes.as_deref() else {
                continue;
            };
            let subject = target.1;
            let output = tx.schema.numbered(target.0)?.output();
            // A failed comparison is neither a new dispute nor an absent one.
            // Keep each pair for the same disclosure check as a known dispute.
            let prior = match (ours(target)?, theirs(target)?) {
                (Ok(left), Ok(right)) => [left, right],
                (Err(fault), _) | (_, Err(fault)) => {
                    for &(relation, (a, b)) in pairs.iter() {
                        disputes.unreadable.push((
                            DisputePair {
                                subject,
                                output,
                                relation,
                                rows: [a, b],
                            },
                            fault.clone(),
                        ));
                    }
                    continue;
                }
            };
            let reported = |pair| {
                prior.iter().flatten().any(|answer| {
                    answer
                        .disputes
                        .as_ref()
                        .is_some_and(|set| set.contains(pair))
                })
            };
            for pair @ &(relation, (a, b)) in pairs.iter() {
                if reported(pair) {
                    continue;
                }
                // An exclusive row fixes the branch order. When both are
                // shared, keep the producer's canonical (min, max) pair.
                let (rows, by_endpoint) = match (origin(a)?, origin(b)?) {
                    (TargetOnly, SourceOnly | Shared | Neither)
                    | (Shared | Neither, SourceOnly) => ([a, b], false),
                    (SourceOnly, TargetOnly | Shared | Neither)
                    | (Shared | Neither, TargetOnly) => ([b, a], false),
                    (Shared, Shared) => ([a, b], true),
                    _ => {
                        disputes.blocked.push(DisputePair {
                            subject,
                            output,
                            relation,
                            rows: [a, b],
                        });
                        continue;
                    }
                };
                disputes.reviewable.push(DerivedDispute {
                    subject,
                    output,
                    relation,
                    rows,
                    by_endpoint,
                });
            }
        }
        Ok(disputes)
    }
}

impl Tx {
    pub fn has_disputes(&self) -> bool {
        !self.disputes.reviewable.is_empty() || !self.disputes.unreadable.is_empty()
    }

    pub(crate) fn unreadable_disputes(&self) -> &[(DisputePair, Arc<worth_store::Error>)] {
        &self.disputes.unreadable
    }

    pub(crate) fn derived_conflicts(&self) -> &[DerivedDispute] {
        &self.disputes.reviewable
    }

    pub(crate) fn blocked_disputes(&self) -> &[DisputePair] {
        &self.disputes.blocked
    }

    /// Attaches the edges `choices` keep to the draft of a merge about to
    /// land, under the commit's own work.
    pub fn apply_derived_choices(
        &mut self,
        choices: &Resolutions,
        workers: ExecutionRequestPolicy,
    ) -> Result<(), Error> {
        self.prepare_with(workers, |tx, work| {
            tx.preview_derived_choices(choices, work)
        })
    }

    /// Choices carry identity, never write authority. Reproduce the
    /// outstanding alternatives on a private fork before attaching any
    /// authored edge to the real draft. A choice can expose a further pair.
    /// Every settlement of the fork spends `work`.
    pub fn preview_derived_choices(
        &mut self,
        choices: &Resolutions,
        work: &Work,
    ) -> Result<(), Error> {
        let mut pending = choices.derived.clone();
        while !pending.is_empty() {
            let mut probe = self.settlement_overlay(self.rows.fork()).fork()?;
            probe.unfollowed = self.unfollowed;
            probe.settle_as(AttemptScope::Rehearsal);
            settle_unsealed(&mut probe, work)?;
            let before = pending.len();
            for dispute in probe.derived_conflicts() {
                if let Some(choice) = pending.remove(dispute) {
                    let edge = dispute.edge(choice);
                    self.relate(edge.kind, edge.from, edge.to)?;
                }
            }
            if pending.len() == before {
                // Only pending choices have passed disclosure. History may
                // also be unreadable for an unrelated, hidden pair.
                for (pair, fault) in probe.unreadable_disputes() {
                    let [a, b] = pair.rows;
                    for (rows, by_endpoint) in [([a, b], false), ([b, a], false), ([a, b], true)] {
                        if pending.contains_key(&DerivedDispute {
                            subject: pair.subject,
                            output: pair.output,
                            relation: pair.relation,
                            rows,
                            by_endpoint,
                        }) {
                            return Err(Error::Store((**fault).clone()));
                        }
                    }
                }
                return Err(Error::MergePlanChanged);
            }
        }
        Ok(())
    }
}
