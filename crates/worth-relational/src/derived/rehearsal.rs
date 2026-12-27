//! What an earlier settlement of the same head worked out, offered to a
//! later one. A producer answers from what it reads and nothing else, so one
//! whose every read finds what the earlier run found has the same answer.
//! Each read is proved here against the rows and outputs as they now stand.
//! One that differs, or was never made, runs its producer.
//!
//! The head a merge lands on is offered too. A merge stamps every row either
//! side wrote, and rows that only took a new stamp ask no producer anything.
use std::collections::BTreeMap;
use std::sync::Arc;

use worth_exec::Work;
use worth_id::Stamp;
use worth_ptree::{Count, HeapNodeStore, PTree};
use worth_signal::{NodeId, OutsidePhase, SettleReport, SettledRead};

use super::crossings::crossings;
use super::fault::signal;
use super::state::{DerivedState, GraphReads};
use crate::regions::{RowCrossing, RowRegions};
use crate::rows::{Atom, RowChange, RowKey, RowSpace, StoredCell, AUTHORED};
use crate::schema::{Produced, Schema};
use crate::Error;

/// A finished settlement: its graph and the rows it left.
pub(crate) struct Rehearsed {
    state: DerivedState,
    rows: RowSpace,
}

impl Rehearsed {
    pub(crate) fn new(mut state: DerivedState, rows: RowSpace) -> Self {
        // The answers are in the graph. The paged head behind it, and what
        // that head was itself offered, are not needed to prove a read.
        state.backing = None;
        Self { state, rows }
    }
}

/// An offered settlement and every key that now holds something else. A
/// producer sees what a row holds, never when it was stamped.
#[derive(Clone)]
pub(super) struct Offer {
    prior: Arc<Rehearsed>,
    differing: PTree<RowKey, (), Count, HeapNodeStore>,
}

/// An earlier answer and the reads it rests on, naming this graph's nodes.
pub(crate) struct Part {
    value: Produced,
    reads: Vec<Read>,
}

pub(crate) type Parts = BTreeMap<NodeId, Part>;
type Read = SettledRead<RowKey, RowRegions>;

fn held(row: &Option<Atom>) -> Option<&StoredCell> {
    row.as_ref().map(Atom::cell)
}

impl Offer {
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
        Ok(())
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
                low,
                high,
                part,
                count,
                ..
            } => match self.differs(&low.physical(), &high) {
                Some(_) => None,
                None => Some(SettledRead::Range {
                    source,
                    low,
                    high,
                    part,
                    count,
                    newest: now.range_stamp(&(low..=high))?.newest,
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

    /// Both images of each differing row an index holds. `None` while a
    /// position that children inherit differs: no row of theirs says so.
    fn crossings(
        &self,
        schema: &Schema,
        now: &RowSpace,
    ) -> Result<Option<Vec<RowCrossing>>, Error> {
        let mut keys = Vec::with_capacity(self.differing.len());
        let Ok(_) = self
            .differing
            .visit(.., |_| true, |key, ()| keys.push(*key));
        if keys
            .iter()
            .any(|key| schema.moves_inherited_rank(key.aspect()))
        {
            return Ok(None);
        }
        let changes = keys
            .into_iter()
            .map(|key| {
                Ok(RowChange {
                    key,
                    before: self.prior.rows.get(&key)?,
                    after: now.get(&key)?.map(|row| row.cell().clone()),
                    phase: AUTHORED,
                })
            })
            .collect::<Result<Vec<_>, Error>>()?;
        let changes: Vec<_> = changes.iter().collect();
        crossings(schema, (&self.prior.rows, now), &changes, &[]).map(Some)
    }
}

impl DerivedState {
    /// Offers `prior`, settled from this graph's own opening head, to a
    /// settlement whose first rows are `now`.
    pub(crate) fn offer(&mut self, prior: Arc<Rehearsed>, now: &RowSpace) -> Result<(), Error> {
        let Some(backing) = &mut self.backing else {
            return Ok(());
        };
        let mut differing = PTree::new(HeapNodeStore::new());
        for row in prior.rows.diff(now)?.0 {
            if held(&row.before) != held(&row.after) {
                let Ok(next) = differing.insert(row.key, ());
                differing = next;
            }
        }
        backing.offers.push(Offer { prior, differing });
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
            let prior = Rehearsed::new(self.clone(), opening.clone());
            self.offer(Arc::new(prior), now)?;
        }
        Ok(())
    }

    /// The earlier answer of each of `nodes` that still stands.
    pub(crate) fn rehearsed(&self, nodes: &[NodeId], now: &RowSpace) -> Result<Parts, Error> {
        let mut parts = Parts::new();
        for offer in self.backing.iter().flat_map(|backing| &backing.offers) {
            let mut found = Parts::new();
            for &node in nodes {
                if !parts.contains_key(&node)
                    && let Some(part) = self.answered(offer, node, now)?
                {
                    found.insert(node, part);
                }
            }
            self.keep_uncrossed(offer, &mut found, now)?;
            parts.append(&mut found);
        }
        Ok(parts)
    }

    /// Drops the answers that read a region a differing row has crossed.
    fn keep_uncrossed(
        &self,
        offer: &Offer,
        parts: &mut Parts,
        now: &RowSpace,
    ) -> Result<(), Error> {
        let probes = |part: &Part| {
            (part.reads.iter()).any(|read| matches!(read, SettledRead::Region { .. }))
        };
        if !parts.values().any(probes) {
            return Ok(());
        }
        let moved = offer.crossings(&self.schema, now)?.map(|all| {
            let sourced = all.into_iter().map(|c| (self.source, c));
            sourced.collect::<Vec<_>>()
        });
        parts.retain(|_, part| {
            !probes(part)
                || moved.as_ref().is_some_and(|crossings| {
                    let phase = OutsidePhase {
                        crossings,
                        keys: &[],
                    };
                    self.graph.clear_reads(&part.reads, [Some(phase)]).is_some()
                })
        });
        Ok(())
    }

    /// Settles every waiting node that has an earlier answer, before demand
    /// runs the others.
    pub(crate) fn adopt_rehearsed(
        &mut self,
        now: &RowSpace,
        work: &Work,
    ) -> Result<Vec<SettleReport<Produced>>, Error> {
        let mut settled = Vec::new();
        loop {
            let parts = self.rehearsed(&self.unsettled(), now)?;
            if parts.is_empty() {
                return Ok(settled);
            }
            let nodes: Vec<_> = parts.keys().copied().collect();
            let waiting = self.unsettled().len();
            let compute = self.computations(&nodes, None, None, &parts)?;
            let wave = self.graph.settle_wave(&nodes, work, compute);
            settled.push(wave.map_err(signal)?.0);
            if self.unsettled().len() == waiting {
                return Ok(settled);
            }
        }
    }

    /// What `offer` answered for the target of `node`, where every row it
    /// read holds the same and every output is settled here and equal.
    fn answered(&self, offer: &Offer, node: NodeId, now: &RowSpace) -> Result<Option<Part>, Error> {
        let prior = &offer.prior.state;
        let Some(target) = self.target_of(node) else {
            return Ok(None);
        };
        let Some(from) = prior.node_of(target).filter(|&from| {
            prior.output_of(from) == self.output_of(node)
                && prior.child_spec(from) == self.child_spec(node)
        }) else {
            return Ok(None);
        };
        if !prior.graph.is_current(from).map_err(signal)? {
            return Ok(None);
        }
        // A refusal may name a wait or a fault of its own settlement.
        let Some(value @ Ok(_)) = prior.graph.peek(from).map_err(signal)? else {
            return Ok(None);
        };
        let mut reads = Vec::new();
        for read in prior.graph.recorded_reads(from).map_err(signal)? {
            let read = match read {
                SettledRead::Node { node, tolerant, .. } => {
                    self.same_output(prior, node)?
                        .map(|(node, seen)| SettledRead::Node {
                            node,
                            seen,
                            tolerant,
                        })
                }
                read @ (SettledRead::Row { .. }
                | SettledRead::Range { .. }
                | SettledRead::Region { .. }) => offer.restated(read, now)?,
            };
            let Some(read) = read else {
                return Ok(None);
            };
            reads.push(read);
        }
        Ok(Some(Part {
            value: value.clone(),
            reads,
        }))
    }

    /// The settled node here that shows the output `from` showed in `prior`,
    /// and when it last changed.
    fn same_output(&self, prior: &Self, from: NodeId) -> Result<Option<(NodeId, Stamp)>, Error> {
        let Some(node) = prior.target_of(from).and_then(|t| self.node_of(t)) else {
            return Ok(None);
        };
        let same = self.output_of(node) == prior.output_of(from)
            && self.graph.is_current(node).map_err(signal)?
            && self.graph.peek(node).map_err(signal)? == prior.graph.peek(from).map_err(signal)?;
        if !same {
            return Ok(None);
        }
        Ok(Some((
            node,
            self.graph.explain(node).map_err(signal)?.changed_at,
        )))
    }

    /// Answers a node from `parts` where the graph, too, finds its reads as
    /// they were recorded.
    pub(super) fn replaying<'p>(
        &self,
        parts: &'p Parts,
    ) -> impl Fn(NodeId, &mut GraphReads<'_>) -> Option<Produced> + Sync + use<'p> {
        let clock = self.graph.clock();
        let mut clear = BTreeMap::new();
        for (&node, part) in parts {
            if let Some(proof) = self.graph.clear_reads(&part.reads, []) {
                clear.insert(node, (&part.value, proof));
            }
        }
        move |node, reads| {
            let (value, proof) = clear.get(&node)?;
            reads.replay_exact(clock, proof).then(|| (*value).clone())
        }
    }
}
