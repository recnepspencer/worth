//! Bind a producer's unordered pair to the two contributing heads. Only
//! final settled answers count, including those adopted from a rehearsal.
//! An authored decision is admitted like any other merge write.
use super::{follow_identified_edges, settle::Settlement, settle_unsealed, Tx};
use crate::derived::signal;
use crate::git::{Resolutions, Side};
use crate::rows::{DerivedDispute, Edge};
use crate::Error;
use worth_exec::ExecutionRequestPolicy;
use worth_id::EntityId;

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

impl Settlement {
    pub(super) fn disputes(&self, tx: &Tx) -> Result<Vec<DerivedDispute>, Error> {
        let Some(from) = tx.advancing.merge_source else {
            return Ok(Vec::new());
        };
        let head = tx.rows.base();
        let incoming = &tx.base.commit(from)?.snapshot.rows;
        let origin = |row| -> Result<_, Error> {
            Ok(match (head.placement(row)?, incoming.placement(row)?) {
                (Some(_), None) => Some(Side::Target),
                (None, Some(_)) => Some(Side::Source),
                _ => None,
            })
        };
        let mut disputes = Vec::new();
        for &target in &self.targets {
            let Some(node) = self.state.node_of(target) else {
                continue;
            };
            let Some(Ok((_, emitted))) = self.state.graph.peek(node).map_err(signal)? else {
                continue;
            };
            let Some(pairs) = &emitted.disputes else {
                continue;
            };
            for &(relation, (a, b)) in pairs.iter() {
                // A pair already together on an input isn't introduced by
                // this merge. Neither traversal nor id order picks a side.
                let (left, right) = match (origin(a)?, origin(b)?) {
                    (Some(Side::Target), Some(Side::Source)) => (a, b),
                    (Some(Side::Source), Some(Side::Target)) => (b, a),
                    _ => continue,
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
