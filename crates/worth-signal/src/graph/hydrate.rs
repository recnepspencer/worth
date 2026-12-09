//! Starting a freshly declared graph from settled parts: every check runs
//! before anything changes, so refused parts leave the graph as it was,
//! and accepted ones start their nodes clean, indexed under every key,
//! aspect, range and node they read.

use std::collections::BTreeMap;

use worth_id::Stamp;
use worth_ptree::{CountAndMaxStamp, NodeStore, Stamped};

use crate::graph::dependency::Dep;
use crate::graph::node::{Condition, EvaluationMode, NodeId};
use crate::graph::settled::{SettledNode, SettledParts, SettledRead};
use crate::graph::slot::ChangeStamps;
use crate::graph::source::SourceId;
use crate::graph::Graph;
use crate::Error;

impl<K, V, R, N> Graph<K, V, R, N>
where
    K: Ord + Clone + Send + Sync,
    V: Clone + PartialEq + Send + Sync,
    R: Stamped + Clone + PartialEq + Send + Sync,
    N: NodeStore<K, R, CountAndMaxStamp, Handle: Send + Sync, Error: Send> + Clone + Send + Sync,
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
    /// than its output's, node reads in a cycle, a `When` gate the parts do
    /// not show open and read first, or a row or range read that the
    /// snapshot does not show.
    pub fn hydrate_settled(&mut self, parts: SettledParts<K, V>) -> Result<(), Error<N::Error>> {
        self.admit_settled(&parts)?;
        self.install_settled(parts);
        self.assert_structure();
        Ok(())
    }

    /// Checks every node and read of `parts`.
    fn admit_settled(&self, parts: &SettledParts<K, V>) -> Result<(), Error<N::Error>> {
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
        for settled in &parts.nodes {
            self.admit_gate(settled, &named)?;
            for read in &settled.reads {
                self.admit_read(settled.node, read, &named)?;
            }
        }
        acyclic(&parts.nodes)
    }

    fn admit_node(
        &self,
        settled: &SettledNode<K, V>,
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
                || !self.branch.dependents[node.index()].is_empty() =>
            {
                invalid
            }
            None => Ok(()),
            Some(derived)
                if !ordered
                    || self.branch.slots[node.index()].evaluated
                    || derived.mode() == EvaluationMode::Async
                    || matches!(derived.condition, Some(Condition::Temporal(_))) =>
            {
                invalid
            }
            Some(_) => Ok(()),
        }
    }

    /// A node behind a `When` gate settled only while the gate was open,
    /// having read its predicate first and exactly.
    fn admit_gate(
        &self,
        settled: &SettledNode<K, V>,
        named: &BTreeMap<usize, &SettledNode<K, V>>,
    ) -> Result<(), Error<N::Error>> {
        let condition = self
            .schema
            .derived(settled.node.index())
            .and_then(|derived| derived.condition);
        let Some(Condition::When {
            node: predicate,
            holds,
        }) = condition
        else {
            return Ok(());
        };
        let open = named
            .get(&predicate.index())
            .filter(|gate| gate.node == predicate)
            .is_some_and(|gate| gate.value.as_ref().is_some_and(holds));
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
        read: &SettledRead<K>,
        named: &BTreeMap<usize, &SettledNode<K, V>>,
    ) -> Result<(), Error<N::Error>> {
        let invalid = Err(Error::InvalidSettled { node: reader });
        match read {
            SettledRead::Node {
                node,
                seen,
                tolerant,
            } => {
                let upstream = named
                    .get(&node.index())
                    .filter(|upstream| upstream.node == *node);
                let stamp = upstream.map(|upstream| match tolerant {
                    true => upstream.changed_beyond_tolerance,
                    false => upstream.changed,
                });
                match stamp == Some(*seen) && *node != reader {
                    true => Ok(()),
                    false => invalid,
                }
            }
            SettledRead::Row {
                source,
                key,
                present,
                ..
            } => {
                self.known_source(*source)?;
                let now = self.row_at(source.index(), key)?.is_some();
                match now == *present {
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
    fn install_settled(&mut self, parts: SettledParts<K, V>) {
        let revision = parts.revision;
        self.branch.revision = revision;
        for settled in parts.nodes {
            let node = settled.node.index();
            let deps = settled
                .reads
                .into_iter()
                .map(|read| dep_of(read, revision))
                .collect();
            self.relink(node, deps);
            let slot = self.branch.slots.get_mut(node);
            slot.value = settled.value;
            slot.anchor = settled.anchor;
            slot.stamps = ChangeStamps {
                exact: settled.changed,
                tolerant: settled.changed_beyond_tolerance,
            };
            slot.evaluated = true;
            slot.held = false;
            self.branch.marks.set(node, false);
            self.branch.eager_marked.remove(&node);
        }
    }
}

/// Refuses node reads in a cycle, naming a node on or behind one: no
/// evaluation reads a node downstream of itself. Every node read names a
/// node of the parts, which [`Graph::admit_read`] checked first.
fn acyclic<K, V, E>(nodes: &[SettledNode<K, V>]) -> Result<(), Error<E>> {
    let at: BTreeMap<usize, usize> = nodes
        .iter()
        .enumerate()
        .map(|(at, settled)| (settled.node.index(), at))
        .collect();
    let mut readers = vec![Vec::new(); nodes.len()];
    let mut unread = vec![0usize; nodes.len()];
    for (reader, settled) in nodes.iter().enumerate() {
        for read in &settled.reads {
            if let SettledRead::Node { node, .. } = read
                && let Some(upstream) = at.get(&node.index())
            {
                readers[*upstream].push(reader);
                unread[reader] += 1;
            }
        }
    }
    let mut ready: Vec<usize> = (0..nodes.len()).filter(|node| unread[*node] == 0).collect();
    while let Some(node) = ready.pop() {
        for reader in &readers[node] {
            unread[*reader] -= 1;
            if unread[*reader] == 0 {
                ready.push(*reader);
            }
        }
    }
    match unread.iter().position(|left| *left > 0) {
        Some(at) => Err(Error::InvalidSettled {
            node: nodes[at].node,
        }),
        None => Ok(()),
    }
}

/// The dependency `read` records, its row reads as of `revision`.
fn dep_of<K>(read: SettledRead<K>, revision: Stamp) -> Dep<K> {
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
        SettledRead::Row {
            source,
            key,
            aspects,
            present,
        } => Dep::Row {
            source: source.index(),
            key,
            aspects,
            read_at: revision,
            present,
        },
        SettledRead::Range {
            source,
            low,
            high,
            count,
            newest,
        } => Dep::Range {
            source: source.index(),
            low,
            high,
            seen: CountAndMaxStamp::new(count, newest),
        },
    }
}
