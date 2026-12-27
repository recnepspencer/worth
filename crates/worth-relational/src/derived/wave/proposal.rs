//! A private graph's node numbers and phase stamps do not travel. Carry
//! logical targets and exact reads, index regions among them.
use super::{
    signal, Bucket, DerivedReport, DerivedState, Error, IndexSet, NodeId, Probes, RowSpace, Target,
    Work,
};
use crate::regions::{RowCrossing, RowRegions};
use crate::rows::{phase_stamp, RowChange, RowKey};
use crate::schema::Produced;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use worth_id::Stamp;
use worth_signal::{OutsidePhase, SettledRead, SourceId, Tick};

struct Computed {
    value: Produced,
    reads: Vec<SettledRead<RowKey, RowRegions>>,
    probes: Probes,
}

struct Input {
    target: Target,
    row: RowKey,
    value: Produced,
    private: bool,
}

/// One publication the worker did not see: its rows before and after, and
/// what it changed. `None` when that evidence is gone.
pub(crate) type Outside<'a> = Option<(&'a RowSpace, &'a RowSpace, &'a [RowChange])>;

/// An outside phase as the graph's proof asks for it.
struct Moved {
    crossings: Vec<(SourceId, RowCrossing)>,
    keys: Vec<(SourceId, RowKey)>,
}

pub(crate) struct Proposal {
    clock: Tick,
    base: Stamp,
    members: BTreeMap<Target, (RowKey, Option<Computed>)>,
    upstream: BTreeMap<NodeId, Input>,
}

impl DerivedState {
    /// Run a stage only on the worker's graph. A blocked sibling, unbound
    /// lookup or refusal has no transferable answer.
    pub(crate) fn propose(
        &mut self,
        bucket: &Bucket,
        roots: (&RowSpace, &IndexSet),
        base: &DerivedState,
        work: &Work,
    ) -> Result<Option<Proposal>, Error> {
        self.graph.track_unbound_producers();
        let compute = self.computations(&bucket.nodes, roots)?;
        let wave = self
            .graph
            .evaluate_wave(&bucket.nodes, work, compute)
            .map_err(signal)?;
        if !self.graph.wave_holds(&wave) {
            return Ok(None);
        }
        let (report, records) = self.graph.accept_wave(wave).map_err(signal)?;
        if !self.graph.take_unbound_producers().is_empty() {
            return Ok(None);
        }
        let mut computed: BTreeMap<_, _> = records.into_iter().collect();
        let nodes = self.finish_bucket(
            &bucket.nodes,
            report,
            computed.iter().map(|(&id, &p)| (id, p)),
            &mut DerivedReport::default(),
            false,
        )?;
        let mut proposal = Proposal {
            clock: self.graph.clock(),
            base: base.revision(),
            members: BTreeMap::new(),
            upstream: BTreeMap::new(),
        };
        for node in nodes {
            let Some(target) = self.target_of(node) else {
                return Ok(None);
            };
            let Some(key) = self.output_of(node) else {
                return Ok(None);
            };
            let result = if let Some(probes) = computed.remove(&node) {
                let Some(result) = proposal.capture(self, base, node, probes) else {
                    return Ok(None);
                };
                Some(result)
            } else {
                None
            };
            proposal.members.insert(target, (key, result));
        }
        Ok(Some(proposal))
    }

    /// Run the ordinary verifier and ledger on the actual graph, including
    /// clean cutoffs. Only substitute a producer result after re-recording all
    /// its exact dependencies, and only with proof that no phase of `outside`
    /// reached a region or range it read, empty ones included. The receiving
    /// graph's own marks say nothing about reads recorded elsewhere. Never
    /// install slots from a speculative fork.
    pub(crate) fn accept(
        &mut self,
        bucket: &Bucket,
        roots: (&RowSpace, &IndexSet),
        (proposal, outside): (Proposal, Vec<Outside<'_>>),
        work: &Work,
        report: &mut DerivedReport,
        canonical: bool,
    ) -> Result<(Vec<NodeId>, bool), Error> {
        let compute = self.computations(&bucket.nodes, roots)?;
        let clock = proposal.clock;
        let candidates = proposal.rebind(self, bucket);
        let outside: Vec<_> = outside
            .into_iter()
            .map(|phase| self.moved(phase?))
            .collect();
        let mut clear = BTreeMap::new();
        for (&node, part) in candidates.iter().flatten() {
            let phases = outside.iter().map(|phase| {
                let phase = phase.as_ref()?;
                Some(OutsidePhase {
                    crossings: &phase.crossings,
                    keys: &phase.keys,
                })
            });
            if let Some(proof) = self.graph.clear_reads(&part.reads, phases) {
                clear.insert(node, (part, proof));
            }
        }
        let missed = AtomicBool::new(candidates.is_none());
        let (settled, records) = self
            .graph
            .settle_wave(&bucket.nodes, work, |node, reads| {
                if let Some((part, proof)) = clear.get(&node)
                    && reads.replay_exact(clock, proof)
                {
                    return Ok((part.value.clone(), part.probes));
                }
                missed.store(true, Ordering::Relaxed);
                compute(node, reads)
            })
            .map_err(signal)?;
        let nodes = self.finish_bucket(&bucket.nodes, settled, records, report, canonical)?;
        let reused = !missed.into_inner() && nodes.len() == bucket.nodes.len();
        Ok((nodes, reused))
    }
}

impl DerivedState {
    /// Both images of each row `outside` moved, and each key as the source's
    /// rows are keyed. Images that cannot be read leave no evidence.
    fn moved(
        &self,
        (before, after, changes): (&RowSpace, &RowSpace, &[RowChange]),
    ) -> Option<Moved> {
        let named: Vec<_> = changes.iter().collect();
        let crossings = crate::indexes::crossings(
            &self.schema,
            (before, after),
            &named,
            &self.inherited_moves(&named).ok()?,
        )
        .ok()?;
        let source = self.source;
        Some(Moved {
            crossings: crossings.into_iter().map(|c| (source, c)).collect(),
            keys: changes.iter().map(|c| (source, c.key.physical())).collect(),
        })
    }
}

impl Proposal {
    fn capture(
        &mut self,
        state: &DerivedState,
        base: &DerivedState,
        node: NodeId,
        probes: Probes,
    ) -> Option<Computed> {
        let value = state.graph.peek(node).ok()??;
        if value.is_err() {
            return None;
        }
        let reads = state.graph.recorded_reads(node).ok()?.collect::<Vec<_>>();
        for read in &reads {
            if let SettledRead::Node { node, .. } = read {
                let target = state.target_of(*node)?;
                // A newly declared or previously dirty producer can have
                // a different serial stamp. A clean external input cannot.
                let private =
                    base.node_of(target) != Some(*node) || !base.graph.is_current(*node).ok()?;
                self.upstream.insert(
                    *node,
                    Input {
                        target,
                        private,
                        row: state.output_of(*node)?,
                        value: state.graph.peek(*node).ok()??.clone(),
                    },
                );
            }
        }
        Some(Computed {
            value: value.clone(),
            reads,
            probes,
        })
    }

    fn rebind(
        mut self,
        state: &DerivedState,
        bucket: &Bucket,
    ) -> Option<BTreeMap<NodeId, Computed>> {
        if self.clock != state.graph.clock() || bucket.nodes.len() != self.members.len() {
            return None;
        }
        let mut bound = BTreeMap::new();
        for &node in &bucket.nodes {
            let (key, part) = self.members.remove(&state.target_of(node)?)?;
            if state.output_of(node)? != key {
                return None;
            }
            let Some(mut part) = part else { continue };
            for read in &mut part.reads {
                if let SettledRead::Node { node, seen, .. } = read {
                    let input = self.upstream.get(node)?;
                    let id = state.node_of(input.target)?;
                    // Equal stamps alone cannot distinguish repeated publication
                    // at one revision. Check the exact output and binding too.
                    if state.output_of(id)? != input.row
                        || state.graph.peek(id).ok()?? != &input.value
                    {
                        return None;
                    }
                    if input.private {
                        *seen = state.graph.explain(id).ok()?.changed_at;
                    } else if id != *node {
                        return None;
                    }
                    *node = id;
                }
            }
            bound.insert(node, part);
        }
        Some(bound)
    }

    /// Only translate versions of verified private writes. The newest
    /// member of a range can itself be private, e.g. a disclosure edge.
    pub(crate) fn translate(
        &mut self,
        private: &[RowChange],
        actual: &[RowChange],
        clock: u64,
    ) -> bool {
        let mut stamps = BTreeMap::new();
        for (a, b) in private.iter().zip(actual) {
            if a.key != b.key
                || a.after != b.after
                || a.before.as_ref().map(|v| v.cell()) != b.before.as_ref().map(|v| v.cell())
            {
                return false;
            }
            let old = phase_stamp(clock, a.phase);
            let new = phase_stamp(clock, b.phase);
            if stamps.insert(old, new).is_some_and(|prior| prior != new) {
                return false;
            }
        }
        for part in self
            .members
            .values_mut()
            .filter_map(|(_, part)| part.as_mut())
        {
            for read in &mut part.reads {
                match read {
                    SettledRead::Range {
                        newest: Some(stamp),
                        ..
                    }
                    | SettledRead::Row {
                        seen: Some(stamp), ..
                    } if *stamp > self.base => {
                        let Some(real) = stamps.get(stamp) else {
                            return false;
                        };
                        *stamp = *real;
                    }
                    SettledRead::Range { .. }
                    | SettledRead::Row { .. }
                    | SettledRead::Region { .. }
                    | SettledRead::Node { .. } => {}
                }
            }
        }
        true
    }
}
