//! What an earlier settlement of the same head worked out, offered to a
//! later one. A producer answers from what it reads and nothing else, so one
//! whose every read finds what the earlier run found has the same answer.
//! Each read is proved here against the rows and outputs as they now stand.
//! One that differs, or was never made, runs its producer.
//!
//! The head a merge lands on is offered too. A merge stamps every row either
//! side wrote, and rows that only took a new stamp ask no producer anything.
//!
//! An answer nobody can prove runs its producer again. That is so of one
//! kept without its reads, and of a terminal producer, which reads its
//! subject's opening head outside the graph, unless all it read there was
//! kept beside the answer.
use std::collections::{btree_map::Entry, BTreeMap, BTreeSet};
use std::sync::Arc;

use worth_id::Stamp;
use worth_ptree::{Count, HeapNodeStore, PTree};
use worth_signal::{NodeId, SettledRead};

use super::fault::signal;
use super::state::{DerivedState, GraphReads};
use super::Target;
use crate::regions::RowRegions;
use crate::rows::{ownership, Atom, Draft, ReadSet, RowChange, RowKey, RowSpace, StoredCell};
use crate::schema::{Opened, Parents, Produced};
use crate::Error;

mod moved;

use moved::Moved;

/// All that each terminal producer's answer rests on outside the graph: what
/// its last run read of the opening head, even if nothing. A target absent
/// here has an answer that nothing proves.
#[derive(Clone, Default)]
pub(crate) struct Opening(BTreeMap<Target, ReadSet>);

impl Opening {
    /// Fences what the producers of one wave read, and keeps it for each
    /// answer it is the whole of.
    pub(crate) fn record(&mut self, state: &DerivedState, wave: Parents<'_>, rows: &mut Draft) {
        for (node, opened) in wave.into_seen() {
            rows.adopt(opened.reads.clone());
            let Some(target) = state.target_of(node) else {
                continue;
            };
            if opened.whole && state.departing_slot(target).is_some() {
                self.0.insert(target, opened.reads);
            } else {
                self.0.remove(&target);
            }
        }
    }

    /// Rows and ranges named, over every answer.
    pub(crate) fn named(&self) -> usize {
        self.0.values().map(ReadSet::named).sum()
    }
}

/// A finished settlement: its graph, the rows it left, and what producers
/// read of the head it opened, which no graph records.
pub(crate) struct Rehearsed {
    state: DerivedState,
    rows: RowSpace,
    opening: Opening,
}

impl Rehearsed {
    pub(crate) fn new(mut state: DerivedState, rows: RowSpace, opening: Opening) -> Self {
        // The answers are in the graph. The paged head behind it, and what
        // that head was itself offered, are not needed to prove a read.
        state.backing = None;
        Self {
            state,
            rows,
            opening,
        }
    }
}

/// An offered settlement and every key that now holds something else. A
/// producer sees what a row holds, never when it was stamped.
#[derive(Clone)]
pub(super) struct Offer {
    prior: Arc<Rehearsed>,
    differing: PTree<RowKey, (), Count, HeapNodeStore>,
    moved: Moved,
}

/// An earlier answer and the reads it rests on, naming this graph's nodes.
pub(crate) struct Part {
    cost: Option<worth_exec::CostRecord>,
    value: Produced,
    reads: Vec<Read>,
    /// A terminal producer's rows, and what it read of its opening head.
    opening: Option<(RowKey, ReadSet)>,
}

pub(crate) type Parts = BTreeMap<NodeId, Part>;
type Read = SettledRead<RowKey, RowRegions>;

fn held(row: &Option<Atom>) -> Option<&StoredCell> {
    row.as_ref().map(Atom::cell)
}

impl Offer {
    fn new(prior: Arc<Rehearsed>, now: &RowSpace) -> Result<Self, Error> {
        let mut differing = PTree::new(HeapNodeStore::new());
        prior.rows.diff(now, |row| {
            if held(&row.before) != row.after.as_ref() {
                let Ok(next) = differing.insert(row.key, ());
                differing = next;
            }
            Ok(())
        })?;
        let moved = Moved::new(&prior, &differing, now)?;
        Ok(Self {
            prior,
            differing,
            moved,
        })
    }

    /// Compares again each row that has just been written.
    pub(super) fn follow(&mut self, written: &[&RowChange], now: &RowSpace) -> Result<(), Error> {
        for RowChange { key, .. } in written {
            let (then, now) = (self.prior.rows.get(key)?, now.get(key)?);
            let Ok(differing) = if held(&then) == held(&now) {
                self.differing.remove(key)
            } else {
                self.differing.insert(*key, ())
            };
            self.differing = differing;
        }
        let written: BTreeSet<_> = written.iter().map(|change| change.key).collect();
        self.moved
            .follow(&self.prior, (&self.differing, &written), now)
    }

    /// `read` as this settlement would record it, unless what it read has
    /// been replaced.
    fn restated(&self, read: Read, now: &RowSpace) -> Result<Option<Read>, Error> {
        Ok(match read {
            SettledRead::Row { source, key, .. } => match self.differs(&key, &key) {
                Some(_) => None,
                None => Some(SettledRead::Row {
                    source,
                    key,
                    seen: now.get(&key)?.map(|row| row.stamp()),
                }),
            },
            SettledRead::Range {
                source,
                keys,
                count,
                ..
            } => match self.differs(&keys.low.physical(), &keys.high) {
                Some(_) => None,
                None => Some(SettledRead::Range {
                    source,
                    count,
                    newest: now.range_stamp(&(keys.low..=keys.high))?.newest,
                    keys,
                }),
            },
            read @ (SettledRead::Region { .. } | SettledRead::Node { .. }) => Some(read),
        })
    }

    fn differs(&self, low: &RowKey, high: &RowKey) -> Option<RowKey> {
        let mut found = None;
        let Ok(()) = (self.differing).visit_while(low..=high, false, |key, ()| {
            found = Some(*key);
            false
        });
        found
    }
}

impl DerivedState {
    /// Offers `prior`, settled from this graph's own opening head, to a
    /// settlement whose first rows are `now`.
    pub(crate) fn offer(&mut self, prior: Arc<Rehearsed>, now: &RowSpace) -> Result<(), Error> {
        let Some(backing) = &mut self.backing else {
            return Ok(());
        };
        backing.offers.push(Offer::new(prior, now)?);
        Ok(())
    }

    /// Offers this graph, which `changes` have not marked yet, to its own
    /// settlement where they stamp a row again as it was.
    pub(crate) fn offer_opening(
        &mut self,
        (opening, now): (&RowSpace, &RowSpace),
        changes: &[RowChange],
    ) -> Result<(), Error> {
        let mut changes = changes.iter();
        if changes.any(|change| held(&change.before) == change.after.as_ref()) {
            // The run that settled a terminal producer here opened an earlier
            // head, and what it read of that one is gone.
            let prior = Rehearsed::new(self.clone(), opening.clone(), Opening::default());
            self.offer(Arc::new(prior), now)?;
        }
        Ok(())
    }

    /// The earlier answer of each of `nodes` that still stands.
    pub(crate) fn rehearsed(
        &mut self,
        nodes: &[NodeId],
        now: &RowSpace,
        waiting: &mut BTreeMap<NodeId, (NodeId, usize)>,
    ) -> Result<Parts, Error> {
        let mut parts = Parts::new();
        let mut examined = 0;
        for offer in self.backing.iter().flat_map(|backing| &backing.offers) {
            for &node in nodes {
                if let Entry::Vacant(open) = parts.entry(node) {
                    examined += 1;
                    if let Some(part) = self.answered(offer, node, now, waiting)? {
                        waiting.remove(&node);
                        open.insert(part);
                    }
                }
            }
        }
        self.count_examined(examined);
        Ok(parts)
    }

    /// The rows `target` writes, if its producer is a terminal one.
    fn departing_slot(&self, target: Target) -> Option<RowKey> {
        let decl = self.schema.numbered(target.0).ok()?;
        decl.observes_departures()
            .then(|| ownership(target.1, decl.output()))
    }

    fn count_examined(&mut self, examined: u64) {
        if let Some(backing) = &mut self.backing {
            backing.examined += examined;
        }
    }

    /// Times an offered answer's reads were gone through.
    pub(crate) fn examined(&self) -> u64 {
        self.backing.as_ref().map_or(0, |backing| backing.examined)
    }

    /// The node of `prior` that answered for the target of `node` as this
    /// graph declares it.
    fn earlier(&self, prior: &Self, node: NodeId) -> Option<(Target, NodeId)> {
        let target = self.target_of(node)?;
        let from = prior.node_of(target)?;
        let same = prior.output_of(from) == self.output_of(node)
            && prior.child_spec(from) == self.child_spec(node);
        same.then_some((target, from))
    }

    /// What `offer` answered for the target of `node`, where every row it
    /// read holds the same and every output is settled here and equal.
    fn answered(
        &self,
        offer: &Offer,
        node: NodeId,
        now: &RowSpace,
        waiting: &mut BTreeMap<NodeId, (NodeId, usize)>,
    ) -> Result<Option<Part>, Error> {
        let prior = &offer.prior.state;
        let Some((target, from)) = self.earlier(prior, node) else {
            return Ok(None);
        };
        // A committed opening is already paid. A provisional computation
        // whose record overflowed must run again, even if its reads stand.
        let cost = match prior.costs.as_ref().and_then(|costs| costs.get(&target)) {
            Some(None) => return Ok(None),
            Some(Some(cost)) => Some(cost.clone()),
            None => None,
        };
        if !prior.graph.is_current(from).map_err(signal)? {
            return Ok(None);
        }
        // A refusal may name a wait or a fault of its own settlement.
        let Some(value @ Ok(_)) = prior.graph.peek(from).map_err(signal)? else {
            return Ok(None);
        };
        let opening = match self.departing_slot(target) {
            Some(writer) => match offer.prior.opening.0.get(&target) {
                Some(reads) => Some((writer, reads.clone())),
                None => return Ok(None),
            },
            None => None,
        };
        let mut reads = Vec::new();
        let mut pending = None;
        let decl = self.schema.numbered(target.0)?;
        for read in prior.graph.recorded_reads(from).map_err(signal)? {
            // A reusable unranked answer can have a dynamic operand in
            // its own group. Check the rest of the offer before waiting,
            // since a changed selector can remove this dependency.
            if let SettledRead::Node { node: input, .. } = &read
                && matches!(decl.order, crate::Order::Unranked)
                && let Some(t) = prior.target_of(*input)
                && self.schema.numbered(t.0)?.group == decl.group
                && let Some(input) = self.node_of(t)
                && !self.graph.is_current(input).map_err(signal)?
            {
                pending = Some(input);
                continue;
            }
            let read = match read {
                SettledRead::Node { node, observed, .. } => self
                    .same_output(prior, node, observed)?
                    .map(|(node, seen)| SettledRead::Node {
                        node,
                        seen,
                        observed,
                    }),
                SettledRead::Region { .. } if offer.moved.reached(from) => None,
                read @ (SettledRead::Row { .. }
                | SettledRead::Range { .. }
                | SettledRead::Region { .. }) => offer.restated(read, now)?,
            };
            let Some(read) = read else {
                return Ok(None);
            };
            reads.push(read);
        }
        if let Some(input) = pending {
            waiting.entry(node).or_insert((input, decl.group));
            return Ok(None);
        }
        // An output held for its readers alone comes without what it read.
        if reads.is_empty() {
            return Ok(None);
        }
        Ok(Some(Part {
            cost,
            value: value.clone(),
            reads,
            opening,
        }))
    }

    /// The settled node here that shows the output `from` showed in `prior`,
    /// and when it last changed.
    fn same_output(
        &self,
        prior: &Self,
        from: NodeId,
        observed: bool,
    ) -> Result<Option<(NodeId, Stamp)>, Error> {
        let Some(node) = prior.target_of(from).and_then(|t| self.node_of(t)) else {
            return Ok(None);
        };
        if self.output_of(node) != prior.output_of(from)
            || !self.graph.is_current(node).map_err(signal)?
        {
            return Ok(None);
        }
        let current = self.graph.peek(node).map_err(signal)?;
        let previous = prior.graph.peek(from).map_err(signal)?;
        let same = match (observed, current, previous) {
            (true, Some(a), Some(b)) => super::state::same_scalar(a, b),
            _ => current == previous,
        };
        if !same {
            return Ok(None);
        }
        let stamps = self.graph.explain(node).map_err(signal)?;
        Ok(Some((
            node,
            if observed {
                stamps.observed_changed_at
            } else {
                stamps.changed_at
            },
        )))
    }

    /// Answers a node from `parts` where the graph, too, finds its reads as
    /// they were recorded.
    pub(super) fn replaying<'p>(
        &self,
        parts: &'p Parts,
    ) -> impl Fn(NodeId, &mut GraphReads<'_>, Option<&Parents<'_>>) -> Option<Produced> + Sync + use<'p>
    {
        let clock = self.graph.clock();
        let mut clear = BTreeMap::new();
        for (&node, part) in parts {
            let proof = self.graph.clear_reads(&part.reads);
            let proof = match &part.cost {
                Some(cost) => proof.with_cost(cost),
                None => proof,
            };
            clear.insert(node, (part, proof));
        }
        move |node, reads, parents| {
            let (part, proof) = clear.get(&node)?;
            // What it read outside the graph stands and is fenced, or it runs.
            let opened = match &part.opening {
                Some((writer, seen)) => {
                    let parents = parents.filter(|parents| parents.proves(writer, seen))?;
                    Some((parents, seen))
                }
                None => None,
            };
            if !reads.replay_exact(clock, proof) {
                return None;
            }
            if let Some((parents, seen)) = opened {
                let (reads, whole) = (seen.clone(), true);
                parents.saw(node, Opened { reads, whole });
            }
            Some(part.value.clone())
        }
    }
}

/// Only the proof missing from a gesture's paged derived head. The answers
/// themselves live in that head, including those settled on earlier frames.
#[derive(Clone)]
pub(crate) struct Gesture {
    pub(crate) base: (worth_id::CommitId, u64),
    pub(crate) program: Option<crate::schema::Schema>,
    pub(crate) posture: Option<[[u8; 32]; 2]>,
    targets: super::target::TargetSet,
    costs: BTreeMap<Target, Option<worth_exec::CostRecord>>,
    opening: Opening,
}

impl Gesture {
    pub(crate) fn opened(head: worth_id::CommitId, generation: u64) -> Self {
        Self {
            base: (head, generation),
            program: None,
            posture: None,
            targets: Default::default(),
            costs: Default::default(),
            opening: Opening::default(),
        }
    }

    pub(crate) fn record_frame(&mut self, state: &DerivedState, opening: &Opening) {
        for target in state.changed_targets.iter() {
            self.targets.insert(target);
            self.costs.remove(&target);
            self.opening.0.remove(&target);
        }
        if let Some(costs) = &state.costs {
            self.costs.extend(costs.clone());
        }
        self.opening.0.extend(opening.0.clone());
    }
}

impl super::BranchDerived {
    /// Hydrate only the gesture's work, with its final dependencies, and
    /// submit it to the same read-by-read proof as an unpublished draft.
    pub(crate) fn offer_gesture(
        &self,
        proof: &Gesture,
        rows: &RowSpace,
        state: &mut DerivedState,
        now: &RowSpace,
    ) -> Result<(), Error> {
        let targets = proof.targets.iter().collect::<Vec<_>>();
        let mut prior = self.open_for_changes(&state.schema, (rows, rows), &[], &targets)?;
        if !prior.has_deferred() {
            prior.costs = Some(proof.costs.clone());
            let prior = Rehearsed::new(prior, rows.clone(), proof.opening.clone());
            state.offer(Arc::new(prior), now)?;
        }
        Ok(())
    }
}
