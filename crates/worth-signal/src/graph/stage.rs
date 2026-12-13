//! Partial eager settlement for a host that advances other persistent
//! inputs between waves. The ordinary verifier, cutoff, journal and cone
//! still own every node transition.

use super::bounds::{GraphKey, GraphRow, GraphStore, GraphValue};
use super::evaluate::Interrupt;
use super::{Graph, NodeId, Pending, Reads, SettleReport};
use crate::Error;
use worth_exec::{ChargedBytes, Work};

impl<K: GraphKey, V: GraphValue, R: GraphRow, N: GraphStore<K, R>> Graph<K, V, R, N> {
    /// Invalidate fresh readers whose host-managed predicates changed.
    /// These inputs have no point or range stamp in the graph source.
    pub fn invalidate(&mut self, readers: &[NodeId]) -> Result<Vec<NodeId>, Error<N::Error>> {
        let seeds = self.fresh_nodes(readers)?;
        if seeds.is_empty() {
            return Ok(Vec::new());
        }
        self.branch.hydrated.forget();
        for &node in &seeds {
            if let Some(slot) = self.branch.slots.get_mut(node) {
                slot.recompute = true;
            }
        }
        Ok(self.mark_seeds(self.revision(), &seeds).entered().to_vec())
    }

    fn fresh_nodes(&self, nodes: &[NodeId]) -> Result<Vec<usize>, Error<N::Error>> {
        let mut found = Vec::with_capacity(nodes.len());
        for &node in nodes {
            self.check(node)?;
            if !self.schema.derived(node.index()).is_some_and(|d| {
                d.mode() == super::EvaluationMode::Fresh
                    && d.temporal.is_none()
                    && d.predicate.is_none()
            }) {
                return Err(Error::InvalidRecord { node });
            }
            found.push(node.index());
        }
        found.sort_unstable();
        found.dedup();
        Ok(found)
    }

    /// Evaluate selected fresh nodes against a single accepted host snapshot.
    /// The host supplies the same pure computation bound to this snapshot.
    /// Commit its auxiliary observations only for completed computations,
    /// including equal outputs. Blocked nodes remain marked for a later wave.
    pub fn settle_wave<T: Send>(
        &mut self,
        nodes: &[NodeId],
        work: &Work,
        compute: impl Fn(NodeId, &mut Reads<'_, K, V, R, N>) -> Result<(V, T), Pending> + Sync,
    ) -> Result<(SettleReport<V>, Vec<(NodeId, T)>), Error<N::Error>> {
        let mut ready = self.fresh_nodes(nodes)?;
        ready.retain(|&node| self.branch.marks[node]);
        let wave = super::wave::Wave::new();
        let outcomes = work.map_ordered(&ready, |piece, &node| {
            piece.charge(1, ChargedBytes::ZERO)?;
            let mut observations = None;
            let result = self.evaluate_with(node, Some(&wave), |_, reads| {
                let (value, record) = compute(self.id(node), reads)?;
                observations = Some(record);
                Ok(value)
            });
            match result {
                Ok(outcome) => Ok(Some((node, outcome, observations))),
                Err(Interrupt::Blocked(_)) => Ok(None),
                Err(Interrupt::Failed(e)) => Err(e),
            }
        })?;
        self.accept_wave(outcomes.into_iter().flatten())
    }

    fn accept_wave<T>(
        &mut self,
        mut outcomes: impl Iterator<Item = (usize, super::evaluate::Outcome<K, V>, Option<T>)>,
    ) -> Result<(SettleReport<V>, Vec<(NodeId, T)>), Error<N::Error>> {
        let savepoint = self.savepoint();
        let mut report = SettleReport::default();
        let mut records = Vec::new();
        let result = outcomes.try_for_each(|(node, outcome, record)| {
            self.apply(node, outcome, &mut report)?;
            if let Some(record) = record {
                records.push((self.id(node), record));
            }
            Ok(())
        });
        self.conclude(savepoint, result)?;
        if !self.branch.marks.any() {
            self.branch.frontier.clear();
        }
        Ok((report, records))
    }
}
