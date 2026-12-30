//! Settles waiting nodes from an earlier answer in the order their inputs
//! allow. An answer is looked at once to learn which outputs it waits for
//! and once when the last of them has settled, however long the chain.
use std::collections::{BTreeMap, BTreeSet};

use worth_exec::Work;
use worth_signal::{NodeId, SettleReport, SettledRead};

use super::{Parts, Produced};
use crate::derived::fault::signal;
use crate::derived::state::DerivedState;
use crate::derived::wave::WaveWork;
use crate::rows::RowSpace;
use crate::Error;

/// One node and which offer may answer for it.
type Candidate = (usize, NodeId);

#[derive(Default)]
struct Frontier {
    ready: BTreeSet<Candidate>,
    /// How many unsettled outputs each candidate still waits for.
    blocked: BTreeMap<Candidate, usize>,
    waiting: BTreeMap<NodeId, Vec<Candidate>>,
}

impl Frontier {
    fn admit(&mut self, candidate: Candidate, inputs: BTreeSet<NodeId>) {
        if inputs.is_empty() {
            self.ready.insert(candidate);
            return;
        }
        self.blocked.insert(candidate, inputs.len());
        for input in inputs {
            self.waiting.entry(input).or_default().push(candidate);
        }
    }

    fn settled(&mut self, node: NodeId) {
        for candidate in self.waiting.remove(&node).unwrap_or_default() {
            if let Some(left) = self.blocked.get_mut(&candidate) {
                *left = left.saturating_sub(1);
                if *left == 0 {
                    self.blocked.remove(&candidate);
                    self.ready.insert(candidate);
                }
            }
        }
    }
}

impl DerivedState {
    /// Settles each of `unsettled` that has an earlier answer, before demand
    /// runs the others.
    pub(crate) fn adopt_rehearsed(
        &mut self,
        unsettled: &[NodeId],
        now: &RowSpace,
        work: &Work,
    ) -> Result<Vec<(SettleReport<Produced>, Vec<(NodeId, WaveWork)>)>, Error> {
        let mut frontier = Frontier::default();
        let offers = self.backing.as_ref().map_or(0, |b| b.offers.len());
        for at in 0..offers {
            for &node in unsettled {
                if let Some(inputs) = self.unsettled_inputs((at, node))? {
                    frontier.admit((at, node), inputs);
                }
            }
        }
        let mut waves = Vec::new();
        while !frontier.ready.is_empty() {
            let mut parts = Parts::new();
            for (at, node) in std::mem::take(&mut frontier.ready) {
                if parts.contains_key(&node) || self.graph.is_current(node).map_err(signal)? {
                    continue;
                }
                self.count_examined(1);
                if let Some(offer) = self.backing.as_ref().and_then(|b| b.offers.get(at))
                    && let Some(part) = self.answered(offer, node, now)?
                {
                    parts.insert(node, part);
                }
            }
            if parts.is_empty() {
                continue;
            }
            let nodes: Vec<_> = parts.keys().copied().collect();
            let compute = self.computations(&nodes, None, None, &parts)?;
            let wave = self.graph.settle_wave(&nodes, work, compute);
            waves.push(wave.map_err(signal)?);
            for node in nodes {
                if self.graph.is_current(node).map_err(signal)? {
                    frontier.settled(node);
                }
            }
        }
        Ok(waves)
    }

    /// The outputs `node` waits for before the offer may answer for it, or
    /// `None` if that offer never can.
    fn unsettled_inputs(
        &mut self,
        (at, node): Candidate,
    ) -> Result<Option<BTreeSet<NodeId>>, Error> {
        self.count_examined(1);
        let Some(offer) = self.backing.as_ref().and_then(|b| b.offers.get(at)) else {
            return Ok(None);
        };
        let prior = &offer.prior.state;
        let Some((_, from)) = self.earlier(prior, node) else {
            return Ok(None);
        };
        let mut inputs = BTreeSet::new();
        for read in prior.graph.recorded_reads(from).map_err(signal)? {
            if let SettledRead::Node { node: input, .. } = read {
                let Some(input) = prior.target_of(input).and_then(|t| self.node_of(t)) else {
                    return Ok(None);
                };
                if !self.graph.is_current(input).map_err(signal)? {
                    inputs.insert(input);
                }
            }
        }
        Ok(Some(inputs))
    }
}
