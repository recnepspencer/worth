//! Starting a freshly declared graph from settled parts, whole or a subset
//! at a time: every check runs before anything changes, so refused parts
//! leave the graph as it was, and accepted ones start their nodes clean,
//! indexed under every key, aspect, range and node they read.

use std::collections::BTreeMap;

use worth_id::Stamp;
use worth_ptree::{CountAndMaxStamp, RegionLaw};

use crate::graph::{
    bounds::{GraphKey, GraphRow, GraphStore, GraphValue},
    hot::ChangeStamps,
    node::{EvaluationMode, NodeId},
    regions::CrossingEvidence,
    settled::{dep_of, SettledNode, SettledParts, SettledRead},
    settled_acyclic::acyclic,
    source::SourceId,
    Graph,
};
use crate::{Error, StoreFault};

impl<K: GraphKey, V: GraphValue, R: GraphRow, N: GraphStore<K, R>, G: RegionLaw>
    Graph<K, V, R, N, G>
{
    /// Starts the nodes `parts` names clean at `parts.revision`, which becomes
    /// the graph's revision: a following settlement evaluates none of them, and
    /// later commits invalidate them just as in the exporting graph. Inputs take
    /// their exported values.
    ///
    /// Hydrate only what [`Graph::export_settled`] produced for the same
    /// declarations under the same ids, over row snapshots as of `parts.revision`
    /// (use [`Graph::hydrate_settled_as`] for remapped ids). Refuses with no
    /// effect on stale revisions, unknown or mismatched nodes, already-evaluated,
    /// async or temporally gated nodes, contradictory or cyclic parts, closed
    /// `when` gates, or row/range reads inconsistent with the snapshot or producers.
    pub fn hydrate_settled(
        &mut self,
        parts: SettledParts<K, V, G>,
    ) -> Result<(), StoreFault<N::Error>> {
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
    ) -> Result<(), StoreFault<N::Error>> {
        self.hydrate(parts, Upstream::Hydrated)
    }

    /// [`Graph::hydrate_settled_subset`] for a graph that has settled part
    /// of a commit since: starts more nodes of the export this graph was
    /// hydrated from, at the graph's own revision. No node already here is
    /// touched but a reader of a key the new ones produce.
    ///
    /// A node of `parts` may read any node here that is up to date and last
    /// changed exactly when the read saw it. The caller vouches for what a
    /// stamp cannot tell: every node here came from that export or changed
    /// after it, so an equal change stamp names the exporter's output.
    pub fn extend_settled(
        &mut self,
        parts: SettledParts<K, V, G>,
    ) -> Result<(), StoreFault<N::Error>> {
        self.hydrate(parts, Upstream::Current)
    }

    /// Record producer-value lookups that miss in a partially declared
    /// graph. The owner must resolve these against its cold producer index
    /// before accepting an evaluation (a miss records no source row).
    pub fn track_unbound_producers(&mut self) {
        self.branch.scratch.unbound = Some(Default::default());
    }

    /// Finish tracking and return the distinct keys missed by this pass,
    /// each with the node that looked it up.
    pub fn take_unbound_producers(&mut self) -> std::collections::BTreeSet<(K, NodeId)> {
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
    ) -> Result<(), StoreFault<N::Error>> {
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
    ) -> Result<(), StoreFault<N::Error>> {
        let revision = parts.revision;
        if revision < self.branch.revision {
            return Err(Error::StaleStamp {
                current: self.branch.revision,
                presented: revision,
            }
            .into());
        }
        let mut named = BTreeMap::new();
        for settled in &parts.nodes {
            self.admit_node(settled, revision)?;
            if named.insert(settled.node.index(), settled).is_some() {
                return Err(Error::InvalidSettled { node: settled.node }.into());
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
                return Err(Error::InvalidSettled { node: settled.node }.into());
            }
        }
        Ok(acyclic(&parts.nodes)?)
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
        if standing.revision != self.branch.revision || self.check(node).is_err() {
            return None;
        }
        let slot = self.branch.slots.get(node.index())?;
        let stands = match standing.upstream {
            Upstream::Parts => false,
            Upstream::Hydrated => self.branch.hydrated.stands(standing.revision, node.index()),
            Upstream::Current => slot.evaluated && !slot.held,
        };
        let stamps = self.stamps(node.index());
        (stands && !self.branch.marks[node.index()]).then_some((slot.value.as_ref(), stamps))
    }

    fn admit_node(
        &self,
        settled: &SettledNode<K, V, G>,
        revision: Stamp,
    ) -> Result<(), StoreFault<N::Error>> {
        let node = settled.node;
        self.check(node)?;
        let invalid = Err(Error::InvalidSettled { node }.into());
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
    ) -> Result<(), StoreFault<N::Error>> {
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
            false => Err(Error::InvalidSettled { node: settled.node }.into()),
        }
    }

    fn admit_read(
        &self,
        reader: NodeId,
        read: &SettledRead<K, G>,
        standing: &Standing<'_, K, V, G>,
    ) -> Result<(), StoreFault<N::Error>> {
        let invalid = Err(Error::InvalidSettled { node: reader }.into());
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
            SettledRead::Region { source, .. } => Ok(self.known_source(*source)?),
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

    fn known_source(&self, source: SourceId) -> Result<(), Error> {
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
    /// Any up-to-date node, for a graph the parts' exporter started.
    Current,
}

/// What a node read during admission may see: the parts by node, and what
/// else `upstream` admits.
struct Standing<'a, K, V, G: RegionLaw> {
    named: BTreeMap<usize, &'a SettledNode<K, V, G>>,
    upstream: Upstream,
    revision: Stamp,
}
