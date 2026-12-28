//! Bind a producer's unordered pair to the two contributing heads. Only
//! final settled answers count, including those adopted from a rehearsal.
//! An authored decision is admitted like any other merge write.
use super::{follow_identified_edges, settle::Settlement, settle_unsealed, Tx};
use crate::derived::{signal, DerivedState, Target};
use crate::git::{Resolutions, Side};
use crate::rows::{DerivedDispute, Edge};
use crate::schema::Emissions;
use crate::Error;
use worth_exec::{ExecutionRequestPolicy, Work};
use worth_id::{BranchId, CommitId, EntityId};

impl DerivedDispute {
    pub fn subject(&self) -> EntityId {
        self.subject
    }

    /// The authored edge proposed by this side, winner first.
    pub fn alternative(&self, side: Side) -> Edge {
        let (from, to) = match side {
            Side::Target => (self.target, self.source),
            Side::Source => (self.source, self.target),
        };
        Edge {
            kind: self.relation,
            from,
            to,
        }
    }
}

fn emissions(state: &DerivedState, target: Target) -> Result<Option<&Emissions>, Error> {
    let Some(node) = state.node_of(target) else {
        return Ok(None);
    };
    Ok(match state.graph.peek(node).map_err(signal)? {
        Some(Ok((_, emitted))) => Some(emitted),
        _ => None,
    })
}

/// Usually each input is a paged head. A replay can name an older second
/// parent. Settle that immutable revision once, only if we need its answers.
fn input_answers(
    tx: &Tx,
    work: &Work,
    branch: BranchId,
    head: CommitId,
) -> impl FnMut(Target) -> Result<Option<Emissions>, Error> {
    let kept = tx
        .base
        .derived
        .entry(branch)
        .filter(|entry| entry.head() == head);
    let mut history = None;
    move |target| {
        if let Some(entry) = kept {
            return entry.emissions(target);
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
        Ok(emissions(state, target)?.cloned())
    }
}

impl Settlement {
    pub(super) fn disputes(&self, tx: &Tx, work: &Work) -> Result<Vec<DerivedDispute>, Error> {
        let Some(from) = tx.advancing.merge_source else {
            return Ok(Vec::new());
        };
        let source = tx.base.commit(from)?;
        let mut ours = input_answers(tx, work, tx.branch, tx.reference.head);
        let mut theirs = input_answers(tx, work, source.branch, from);
        let head = tx.rows.base();
        let incoming = &source.snapshot.rows;
        let origin = |row| -> Result<_, Error> {
            Ok(match (head.placement(row)?, incoming.placement(row)?) {
                (Some(_), None) => Some(Side::Target),
                (None, Some(_)) => Some(Side::Source),
                _ => None,
            })
        };
        let mut disputes = Vec::new();
        for &target in &self.targets {
            let Some(pairs) = emissions(&self.state, target)?.and_then(|e| e.disputes.as_deref())
            else {
                continue;
            };
            let prior = [ours(target)?, theirs(target)?];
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
                // One exclusive row fixes both directions. With neither
                // direction justified, refuse instead of guessing by id.
                use Side::{Source, Target};
                let (left, right) = match (origin(a)?, origin(b)?) {
                    (Some(Target), Some(Source) | None) | (None, Some(Source)) => (a, b),
                    (Some(Source), Some(Target) | None) | (None, Some(Target)) => (b, a),
                    _ => return Err(Error::ReleaseUnavailable),
                };
                disputes.push(DerivedDispute {
                    subject: target.1,
                    output: tx.schema.numbered(target.0)?.output(),
                    relation,
                    target: left,
                    source: right,
                });
            }
        }
        Ok(disputes)
    }
}

impl Tx {
    pub fn derived_conflicts(&self) -> &[DerivedDispute] {
        &self.disputes
    }

    /// Choices carry identity, never write authority. Reproduce the
    /// outstanding alternatives on a private fork before attaching any
    /// authored edge to the real draft. A choice can expose a further pair.
    pub fn apply_derived_choices(
        &mut self,
        choices: &Resolutions,
        workers: ExecutionRequestPolicy,
    ) -> Result<(), Error> {
        let mut pending = choices.derived.clone();
        while !pending.is_empty() {
            let mut probe = self.materializer(self.rows.fork())?;
            probe.budget = self.budget;
            probe.unfollowed = self.unfollowed;
            follow_identified_edges(&mut probe)?;
            settle_unsealed(&mut probe, workers)?;
            let before = pending.len();
            for dispute in probe.derived_conflicts() {
                if let Some(side) = pending.remove(dispute) {
                    let edge = dispute.alternative(side);
                    self.relate(edge.kind, edge.from, edge.to)?;
                }
            }
            if pending.len() == before {
                return Err(Error::MergePlanChanged);
            }
        }
        Ok(())
    }
}
