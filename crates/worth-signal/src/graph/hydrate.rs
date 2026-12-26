//! Starting a freshly declared graph from settled parts, whole or a subset
//! at a time: every check runs before anything changes, so refused parts
//! leave the graph as it was, and accepted ones start their nodes clean,
//! indexed under every key, aspect, range and node they read.

use std::collections::BTreeMap;

use worth_id::Stamp;
use worth_ptree::{CountAndMaxStamp, RegionLaw};

use crate::graph::bounds::{GraphKey, GraphRow, GraphStore, GraphValue};
use crate::graph::dependency::Dep;
use crate::graph::hot::ChangeStamps;
use crate::graph::node::{EvaluationMode, NodeId};
use crate::graph::regions::CrossingEvidence;
use crate::graph::settled::{SettledNode, SettledParts, SettledRead};
use crate::graph::settled_acyclic::acyclic;
use crate::graph::source::SourceId;
use crate::graph::Graph;
use crate::Error;

impl<K: GraphKey, V: GraphValue, R: GraphRow, N: GraphStore<K, R>, G: RegionLaw>
    Graph<K, V, R, N, G>
{
    /// Starts the nodes `parts` names clean at `parts.revision`, which
    /// becomes the graph's revision: a following settlement evaluates none
    /// of them, and the first commit that writes a key, aspect or range one
    /// read, or changes a node one read, invalidates it as it would have
    /// in the graph that exported them. Inputs take their exported values.
    ///
    /// Hydrate only what [`Graph::export_settled`] produced for the same
    /// declarations under the same ids, over row snapshots as of
    /// `parts.revision`; [`Graph::hydrate_settled_as`] takes parts exported
    /// under other ids. Refuses, with no effect, a revision older than the
    /// graph's; an id this graph does not have, or a node declared as
    /// another shape; an input without a value or already read by an
    /// evaluated node; a derived node already evaluated, async or
    /// temporally gated; and parts that contradict themselves or the rows:
    /// a node named twice, change stamps after the revision or out of
    /// order, a read of a node not in the parts or seen at another stamp
    /// than its output's, node reads in a cycle, a `when` gate the parts do
    /// not show open and read first, a row or range read that the snapshot
    /// does not show, or a range read over a produced key whose producer
    /// the node does not also read.
    pub fn hydrate_settled(&mut self, parts: SettledParts<K, V, G>) -> Result<(), Error<N::Error>> {
        self.hydrate(parts, Upstream::Parts)
    }

    /// [`Graph::hydrate_settled`] for a subset of what one export settled,
    /// so a graph reopened cold can start the nodes it needs now and leave
    /// the rest to later calls: it costs what `parts` holds and the nodes
    /// they read, whatever the graph's size. Nodes outside `parts` stay as
    /// they were; one not yet hydrated stays not current.
    ///
    /// A node of `parts` may also read a node outside them that an earlier
    /// hydration of this branch admitted at `parts.revision`, while the
    /// graph is still at that revision, so no commit has touched it since:
    /// the read must see it at its admitted change stamps, and links the
    /// reader under it, so the commit that next invalidates it invalidates
    /// the reader too. No other node outside `parts` may be read: an input
    /// declared afresh or a node this graph evaluated itself need not hold
    /// what the exporter's did. Every refusal of
    /// [`Graph::hydrate_settled`] applies, with no effect, so hydrating a
    /// derived node twice is refused, as is an input that a hydrated node
    /// already reads. Parts at a revision newer than the graph's move it
    /// forward, after which nodes admitted before no longer stand.
    pub fn hydrate_settled_subset(
        &mut self,
        parts: SettledParts<K, V, G>,
    ) -> Result<(), Error<N::Error>> {
        self.hydrate(parts, Upstream::Hydrated)
    }

    /// Record producer-value lookups that miss in a partially declared
    /// graph. The owner must resolve these against its cold producer index
    /// before accepting an evaluation (a miss records no source row).
    pub fn track_unbound_producers(&mut self) {
        self.branch.scratch.unbound = Some(Default::default());
    }

    /// Finish tracking and return the distinct keys missed by this pass.
    pub fn take_unbound_producers(&mut self) -> std::collections::BTreeSet<K> {
        self.branch
            .scratch
            .unbound
            .take()
            .map(|keys| {
                keys.into_inner()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
            })
            .unwrap_or_default()
    }

    /// Range stamps advanced by shadowed writes, even when the reader
    /// stayed clean. They must travel with a partial export.
    pub fn take_refreshed_ranges(&mut self) -> Vec<NodeId> {
        std::mem::take(&mut self.branch.scratch.refreshed)
            .into_iter()
            .map(|index| self.id(index))
            .collect()
    }

    fn hydrate(
        &mut self,
        parts: SettledParts<K, V, G>,
        upstream: Upstream,
    ) -> Result<(), Error<N::Error>> {
        self.admit_settled(&parts, upstream)?;
        self.install_settled(parts);
        self.assert_structure();
        Ok(())
    }

    /// Checks every node and read of `parts`.
    fn admit_settled(
        &self,
        parts: &SettledParts<K, V, G>,
        upstream: Upstream,
    ) -> Result<(), Error<N::Error>> {
        let revision = parts.revision;
        if revision < self.branch.revision {
            return Err(Error::StaleStamp {
                current: self.branch.revision,
                presented: revision,
            });
        }
        let mut named = BTreeMap::new();
        for settled in &parts.nodes {
            self.admit_node(settled, revision)?;
            if named.insert(settled.node.index(), settled).is_some() {
                return Err(Error::InvalidSettled { node: settled.node });
            }
        }
        let standing = Standing {
            named,
            upstream,
            revision,
        };
        for settled in &parts.nodes {
            self.admit_gate(settled, &standing)?;
            for read in &settled.reads {
                self.admit_read(settled.node, read, &standing)?;
            }
            if !self.ranges_read_producers(&settled.reads) {
                return Err(Error::InvalidSettled { node: settled.node });
            }
        }
        acyclic(&parts.nodes)
    }

    /// How `node`, read by a node being hydrated, stands: as the parts
    /// settle it, or, where `standing` admits it, as an earlier hydration
    /// at the same revision left it; `None` if neither.
    fn standing_of<'a>(
        &'a self,
        node: NodeId,
        standing: &Standing<'a, K, V, G>,
    ) -> Option<(Option<&'a V>, ChangeStamps)> {
        if let Some(settled) = standing.named.get(&node.index()) {
            let stamps = ChangeStamps {
                exact: settled.changed,
                tolerant: settled.changed_beyond_tolerance,
            };
            return (settled.node == node).then_some((settled.value.as_ref(), stamps));
        }
        let still_at_revision =
            standing.upstream == Upstream::Hydrated && standing.revision == self.branch.revision;
        if !still_at_revision || self.check(node).is_err() {
            return None;
        }
        let stands = self.branch.hydrated.stands(standing.revision, node.index());
        let slot = self.branch.slots.get(node.index())?;
        let stamps = self.stamps(node.index());
        (stands && !self.branch.marks[node.index()]).then_some((slot.value.as_ref(), stamps))
    }

    fn admit_node(
        &self,
        settled: &SettledNode<K, V, G>,
        revision: Stamp,
    ) -> Result<(), Error<N::Error>> {
        let node = settled.node;
        self.check(node)?;
        let invalid = Err(Error::InvalidSettled { node });
        let ordered =
            settled.changed_beyond_tolerance <= settled.changed && settled.changed <= revision;
        if settled.shape != self.shape(node.index()) {
            return invalid;
        }
        match self.schema.derived(node.index()) {
            // A clean reader of an input would miss its new value.
            None if !ordered
                || !settled.reads.is_empty()
                || settled.value.is_none()
                || self.branch.dependents.of(node.index()).next().is_some() =>
            {
                invalid
            }
            None => Ok(()),
            Some(derived)
                if !ordered
                    || self
                        .branch
                        .slots
                        .get(node.index())
                        .is_none_or(|slot| slot.evaluated)
                    || derived.mode() == EvaluationMode::Async
                    || derived.temporal.is_some() =>
            {
                invalid
            }
            Some(_) => Ok(()),
        }
    }

    /// A node behind a `when` gate settled only while the gate was open,
    /// having read its predicate first and exactly.
    fn admit_gate(
        &self,
        settled: &SettledNode<K, V, G>,
        standing: &Standing<'_, K, V, G>,
    ) -> Result<(), Error<N::Error>> {
        let condition = self
            .schema
            .derived(settled.node.index())
            .and_then(|derived| derived.predicate);
        let Some((predicate, holds)) = condition else {
            return Ok(());
        };
        let open = self
            .standing_of(predicate, standing)
            .is_some_and(|(value, _)| value.is_some_and(holds));
        let read_first = matches!(
            settled.reads.first(),
            Some(SettledRead::Node { node, tolerant: false, .. }) if *node == predicate
        );
        match open && read_first {
            true => Ok(()),
            false => Err(Error::InvalidSettled { node: settled.node }),
        }
    }

    fn admit_read(
        &self,
        reader: NodeId,
        read: &SettledRead<K, G>,
        standing: &Standing<'_, K, V, G>,
    ) -> Result<(), Error<N::Error>> {
        let invalid = Err(Error::InvalidSettled { node: reader });
        match read {
            SettledRead::Node {
                node,
                seen,
                tolerant,
            } => {
                let stamp = self
                    .standing_of(*node, standing)
                    .map(|(_, stamps)| match tolerant {
                        true => stamps.tolerant,
                        false => stamps.exact,
                    });
                match stamp == Some(*seen) && *node != reader {
                    true => Ok(()),
                    false => invalid,
                }
            }
            // The parts' rows are the ones the region was read over.
            SettledRead::Region { source, .. } => self.known_source(*source),
            SettledRead::Row { source, key, seen } => {
                self.known_source(*source)?;
                // A read of a row a node produces now would have been a
                // read of that node.
                if self.producer_of(source.index(), key).is_some() {
                    return invalid;
                }
                let now = self.row_stamp(source.index(), key)?;
                match now == *seen {
                    true => Ok(()),
                    false => invalid,
                }
            }
            SettledRead::Range {
                source,
                low,
                high,
                count,
                newest,
                ..
            } => {
                self.known_source(*source)?;
                let summary = self.range_summary(source.index(), low, high)?;
                match summary == CountAndMaxStamp::new(*count, *newest) {
                    true => Ok(()),
                    false => invalid,
                }
            }
        }
    }

    fn known_source(&self, source: SourceId) -> Result<(), Error<N::Error>> {
        match source.index() < self.branch.sources.len() {
            true => Ok(()),
            false => Err(Error::UnknownSource { source }),
        }
    }

    /// Installs admitted parts; nothing here can fail.
    fn install_settled(&mut self, parts: SettledParts<K, V, G>) {
        self.branch.scratch.wave_owner.take();
        let revision = parts.revision;
        self.branch.revision = revision;
        let admitted = parts.nodes.iter().map(|settled| settled.node.index());
        self.branch.hydrated.admit(revision, admitted);
        for settled in parts.nodes {
            let node = settled.node.index();
            let deps = settled.reads.into_iter().map(dep_of).collect();
            self.relink(node, deps);
            // Admission checked every node, so its slot is always found.
            if let Some(slot) = self.branch.slots.get_mut(node) {
                slot.value = settled.value;
                if slot.prior().is_some() {
                    slot.gates().prior = None;
                }
                if settled.anchor.is_some() || slot.anchor().is_some() {
                    slot.gates().anchor = settled.anchor;
                }
                slot.evaluated = true;
                slot.held = false;
                slot.recompute = false;
                slot.crossings = CrossingEvidence::hydrated(&slot.deps.targets);
            }
            if let Some(hot) = self.branch.hot.get_mut(node) {
                hot.stamps = ChangeStamps {
                    exact: settled.changed,
                    tolerant: settled.changed_beyond_tolerance,
                };
                hot.forwarded = false;
            }
            self.branch.marks.set(node, false);
            self.branch.eager_marked.remove(&node);
        }
    }
}

/// Which nodes outside the parts a hydrated node may read.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Upstream {
    /// None: every node read names a node of the parts.
    Parts,
    /// Nodes an earlier hydration admitted at the parts' revision, while
    /// the branch is still at it.
    Hydrated,
}

/// What a node read during admission may see: the parts by node, and what
/// else `upstream` admits.
struct Standing<'a, K, V, G: RegionLaw> {
    named: BTreeMap<usize, &'a SettledNode<K, V, G>>,
    upstream: Upstream,
    revision: Stamp,
}

/// The dependency `read` records.
pub(super) fn dep_of<K, G: RegionLaw>(read: SettledRead<K, G>) -> Dep<K, G> {
    match read {
        SettledRead::Node {
            node,
            seen,
            tolerant,
        } => Dep::Node {
            node: node.index(),
            seen,
            tolerant,
        },
        SettledRead::Row { source, key, seen } => Dep::Row {
            source: source.index(),
            key,
            seen,
        },
        SettledRead::Range {
            source,
            low,
            high,
            part,
            count,
            newest,
        } => Dep::Range {
            source: source.index(),
            keys: std::sync::Arc::new(super::dependency::RangeKeys { low, high, part }),
            seen: CountAndMaxStamp::new(count, newest),
        },
        SettledRead::Region { source, region } => Dep::Region {
            source: source.index(),
            region,
        },
    }
}
