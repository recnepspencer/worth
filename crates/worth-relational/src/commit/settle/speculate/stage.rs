//! Stage capture, rebinding, timestamp translation, and conflict checks for
//! speculative undeclared-footprint waves.
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering};

use worth_exec::Work;
use worth_id::Stamp;
use worth_signal::{NodeId, OutsidePhase, SettledRead, SourceId, Tick};

use super::super::ready::{after, OrderedReady};
use crate::derived::wave::OrderKey;
use crate::derived::{signal, DerivedReport, DerivedState, Target};
use crate::indexes::{IndexSet, Probes};
use crate::regions::{RowCrossing, RowRegions};
use crate::rows::{phase_stamp, RowChange, RowKey, RowSpace};
use crate::schema::{Produced, Schema};
use crate::Error;

#[derive(Clone, Default)]
pub(super) struct WaveWrites {
    pub(super) keys: Vec<(SourceId, RowKey)>,
    pub(super) crossings: Vec<(SourceId, RowCrossing)>,
    pub(super) exact_keys: BTreeSet<RowKey>,
}

pub(super) struct UpstreamRef {
    target: Target,
    row: RowKey,
    value: Produced,
    private: bool,
}

pub(super) struct ComputedNode {
    pub(super) value: Produced,
    pub(super) reads: Vec<SettledRead<RowKey, RowRegions>>,
    pub(super) probes: Probes,
}

pub(super) struct SpecStage {
    pub(super) order: OrderKey,
    pub(super) clock: Tick,
    pub(super) base: Stamp,
    pub(super) base_phases: usize,
    pub(super) private: Vec<RowChange>,
    pub(super) members: BTreeMap<Target, (RowKey, Option<ComputedNode>)>,
    pub(super) upstream: BTreeMap<NodeId, UpstreamRef>,
}

pub(super) struct SpecChain {
    pub(super) rank: u64,
    pub(super) first_order: OrderKey,
    pub(super) stages: Vec<SpecStage>,
}

/// The later stage a chain at `rank` runs next on its private snapshot,
/// chosen from the same frontier its earlier stages maintained.
pub(super) fn next_private_stage(
    ready: &mut OrderedReady,
    (state, base): (&DerivedState, &DerivedState),
    schema: &Schema,
    rank: u64,
) -> Result<Option<(OrderKey, Vec<NodeId>)>, Error> {
    let Some(first) = ready.next_for_rank(state, schema, rank)? else {
        return Ok(None);
    };
    if first.0 .0 == 0 {
        return Ok(Some(first));
    }
    let mut earlier = Vec::new();
    let mut next = Some(first);
    while let Some((order, nodes)) = next.take_if(|(order, _)| *order < (1, rank, 0)) {
        earlier.push((order, nodes));
        next = match after(order) {
            Some(from) => ready.next_ready(state, schema, from)?,
            None => None,
        };
    }
    let Some((next_order, readers)) = next.filter(|(order, _)| (order.0, order.1) == (1, rank))
    else {
        return Ok(None);
    };
    let feeds_index = |writer: NodeId| {
        let Some(w) = (state.target_of(writer)).and_then(|t| schema.numbered(t.0).ok()) else {
            return true;
        };
        schema.indexes().iter().any(|idx| {
            schema.aspect(idx.aspect()).is_ok_and(|a| {
                w.emits.contains(&a.table())
                    || w.output() == a.id()
                    || a.index_sources().contains(&w.output())
            })
        })
    };
    for &node in &readers {
        let cluster = state.output_of(node).map(|k| k.cluster());
        let same_cluster = |id: &NodeId| state.output_of(*id).map(|k| k.cluster()) == cluster;
        if state.crossed(node) && earlier.iter().any(|(_, p)| p.iter().any(same_cluster)) {
            return Ok(None);
        }
        let probes = (state.target_of(node)).and_then(|t| schema.numbered(t.0).ok());
        if probes.is_none_or(|reader| reader.indexed <= 1)
            || !matches!(base.graph.is_current(node), Ok(false))
        {
            continue;
        }
        if earlier.iter().any(|(order, p)| {
            order.2 < next_order.2 && p.iter().any(|id| same_cluster(id) && feeds_index(*id))
        }) {
            return Ok(None);
        }
    }
    Ok(Some((next_order, readers)))
}

pub(super) fn capture_stage(
    state: &mut DerivedState,
    (order, nodes): (OrderKey, &[NodeId]),
    roots: (&RowSpace, &IndexSet),
    (base, base_phases, private): (&DerivedState, usize, &[RowChange]),
    work: &Work,
) -> Result<Option<SpecStage>, Error> {
    state.graph.track_unbound_producers();
    let parts = state.rehearsed(nodes, roots.0)?;
    let compute = state.computations(nodes, Some(roots), None, &parts)?;
    let wave = state
        .graph
        .evaluate_wave(nodes, work, compute)
        .map_err(signal)?;
    if !state.graph.wave_holds(&wave) {
        return Ok(None);
    }
    let (report, records) = state.graph.accept_wave(wave).map_err(signal)?;
    if !state.graph.take_unbound_producers().is_empty() {
        return Ok(None);
    }
    let mut computed: BTreeMap<_, _> = records.into_iter().collect();
    let accepted = state.finish_bucket(
        nodes,
        report,
        std::iter::empty(),
        &mut DerivedReport::default(),
        false,
    )?;
    if accepted.len() != nodes.len() {
        return Ok(None);
    }
    let mut spec = SpecStage {
        order,
        clock: state.graph.clock(),
        base: base.revision(),
        base_phases,
        private: private.to_vec(),
        members: BTreeMap::new(),
        upstream: BTreeMap::new(),
    };
    for node in accepted {
        let Some(target) = state.target_of(node) else {
            return Ok(None);
        };
        let Some(key) = state.output_of(node) else {
            return Ok(None);
        };
        let item = if let Some(probes) = computed.remove(&node) {
            let Some(value) = state.graph.peek(node).ok().flatten() else {
                return Ok(None);
            };
            if value.is_err() {
                return Ok(None);
            }
            let Ok(iter) = state.graph.recorded_reads(node) else {
                return Ok(None);
            };
            let reads: Vec<_> = iter.collect();
            for read in &reads {
                if let SettledRead::Node { node: up, .. } = read {
                    let Some(up_target) = state.target_of(*up) else {
                        return Ok(None);
                    };
                    let Some(up_row) = state.output_of(*up) else {
                        return Ok(None);
                    };
                    let Some(up_val) = state.graph.peek(*up).ok().flatten() else {
                        return Ok(None);
                    };
                    let is_private = base.node_of(up_target) != Some(*up)
                        || !base.graph.is_current(*up).ok().unwrap_or(false);
                    spec.upstream.insert(
                        *up,
                        UpstreamRef {
                            target: up_target,
                            row: up_row,
                            value: up_val.clone(),
                            private: is_private,
                        },
                    );
                }
            }
            Some(ComputedNode {
                value: value.clone(),
                reads,
                probes,
            })
        } else {
            None
        };
        spec.members.insert(target, (key, item));
    }
    Ok(Some(spec))
}

pub(super) fn accept_stage(
    state: &mut DerivedState,
    nodes: &[NodeId],
    roots: (&RowSpace, &IndexSet),
    (mut spec, phases): (SpecStage, &[WaveWrites]),
    (work, report, canonical): (&Work, &mut DerivedReport, bool),
) -> Result<(Vec<NodeId>, bool), Error> {
    let parts = state.rehearsed(nodes, roots.0)?;
    let compute = state.computations(nodes, Some(roots), None, &parts)?;
    let clock = spec.clock;
    let candidates = rebind_stage(&mut spec, state, nodes);
    let mut clear = BTreeMap::new();
    for (&node, part) in candidates.iter().flatten() {
        let outside = phases.iter().map(|phase| {
            Some(OutsidePhase {
                crossings: &phase.crossings,
                keys: &phase.keys,
            })
        });
        if let Some(proof) = state.graph.clear_reads(&part.reads, outside) {
            clear.insert(node, (part, proof));
        }
    }
    let missed = AtomicBool::new(candidates.is_none());
    let (settled, records) = state
        .graph
        .settle_wave(nodes, work, |node, reads| {
            if let Some((part, proof)) = clear.get(&node)
                && reads.replay_exact(clock, proof)
            {
                // Replay every debit separately. When the next one fails,
                // the graph keeps that stop and the work keeps the prefix.
                for &units in &part.probes.charges {
                    if reads.charge(units).is_err() {
                        break;
                    }
                }
                return Ok((part.value.clone(), part.probes.clone()));
            }
            missed.store(true, Ordering::Relaxed);
            compute(node, reads)
        })
        .map_err(signal)?;
    let accepted = state.finish_bucket(nodes, settled, records, report, canonical)?;
    let reused = !missed.into_inner() && accepted.len() == nodes.len();
    Ok((accepted, reused))
}

fn rebind_stage(
    spec: &mut SpecStage,
    state: &DerivedState,
    nodes: &[NodeId],
) -> Option<BTreeMap<NodeId, ComputedNode>> {
    if spec.clock != state.graph.clock() || nodes.len() != spec.members.len() {
        return None;
    }
    let mut bound = BTreeMap::new();
    for &node in nodes {
        let (key, part) = spec.members.remove(&state.target_of(node)?)?;
        if state.output_of(node)? != key {
            return None;
        }
        let Some(mut part) = part else { continue };
        for read in &mut part.reads {
            if let SettledRead::Node { node: up, seen, .. } = read {
                let input = spec.upstream.get(up)?;
                let id = state.node_of(input.target)?;
                if state.output_of(id)? != input.row || state.graph.peek(id).ok()?? != &input.value
                {
                    return None;
                }
                if input.private {
                    *seen = state.graph.explain(id).ok()?.changed_at;
                } else if id != *up {
                    return None;
                }
                *up = id;
            }
        }
        bound.insert(node, part);
    }
    Some(bound)
}

pub(super) fn translate_stage(
    spec: &mut SpecStage,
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
    for part in spec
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
                } if *stamp > spec.base => {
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

pub(super) fn stage_conflicts(settled: &[WaveWrites], chain: &SpecChain) -> bool {
    let Some(first) = chain.stages.first() else {
        // Defer blocked later ranks to the next parallel wave instead of
        // serializing them one by one inside this wave.
        return false;
    };
    for write in settled {
        let computed = first.members.values().filter_map(|(_, c)| c.as_ref());
        for read in computed.flat_map(|c| &c.reads) {
            match read {
                SettledRead::Row { key, .. } => {
                    if write.exact_keys.contains(key)
                        || write.keys.iter().any(|(_, k)| *k == key.physical())
                    {
                        return true;
                    }
                }
                SettledRead::Range { keys, .. } => {
                    let (low, high) = (keys.low, keys.high);
                    if write
                        .keys
                        .iter()
                        .any(|(_, k)| *k >= low.physical() && *k <= high.physical())
                    {
                        return true;
                    }
                }
                SettledRead::Region { region, .. } => {
                    if write.crossings.iter().any(|(_, c)| c.crosses(region)) {
                        return true;
                    }
                }
                SettledRead::Node { .. } => {}
            }
        }
    }
    false
}

pub(super) fn wave_writes(
    schema: &Schema,
    state: &DerivedState,
    rows: (&RowSpace, &RowSpace),
    changes: &[RowChange],
) -> Result<WaveWrites, Error> {
    let named: Vec<_> = changes.iter().collect();
    // Without the crossings no later chain's reads can be proved clear.
    let crossings =
        crate::derived::crossings(schema, rows, &named, &state.inherited_moves(&named)?)?;
    let source = state.source;
    Ok(WaveWrites {
        crossings: crossings.into_iter().map(|c| (source, c)).collect(),
        keys: changes.iter().map(|c| (source, c.key.physical())).collect(),
        exact_keys: changes.iter().map(|c| c.key).collect(),
    })
}
