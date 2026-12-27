//! Ordinary and persisted outputs share the disclosed breadth-first walk.
use super::{
    CausalBudget, DerivedCauseTree, DerivedState, Disclosure, Error, NodeId, ReadView, Reads,
    RowKey, SchemaAspectId, StoredCell, TableId,
};
use crate::derived::Target;
use crate::rows::{ownership, OwnershipRow};
use crate::schema::Local;
use std::collections::BTreeMap;
use worth_id::EntityId;

#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
enum Reader {
    Signal(NodeId),
    Memo(RowKey),
    /// A row the keyed children of `writer`'s producer settled.
    Settled {
        row: RowKey,
        writer: RowKey,
    },
}

/// The settled children of one subject: which node emitted each row, and
/// which node spawned each child.
#[derive(Default)]
struct Ancestry {
    emitters: BTreeMap<Local, NodeId>,
    parents: BTreeMap<Target, NodeId>,
}

type Ancestries = BTreeMap<(u32, EntityId), Ancestry>;

use super::{signal, Reading};

impl Ancestry {
    fn of(state: &DerivedState, decl: u32, subject: EntityId) -> Result<Self, Error> {
        let (mut nodes, mut ancestry) = (Vec::new(), Self::default());
        state.nodes_of_entity(decl, subject, &mut nodes);
        for node in nodes {
            let settled = state.graph.peek(node).map_err(signal)?;
            let (Some(target), Some(Ok((_, emitted)))) = (state.target_of(node), settled) else {
                continue;
            };
            let depth = target.depth().saturating_add(1);
            for key in emitted.children.keys() {
                let child = Target::slot(decl, subject, depth, key.as_bytes());
                ancestry.parents.insert(child, node);
            }
            for local in emitted.rows.keys() {
                ancestry.emitters.insert(local.clone(), node);
            }
        }
        Ok(ancestry)
    }
}

impl ReadView {
    fn dependencies<F: Ord>(
        &self,
        state: &DerivedState,
        node: NodeId,
        disclosure: &Disclosure<'_>,
        project: &dyn Fn(TableId, SchemaAspectId) -> Option<F>,
    ) -> Result<BTreeMap<StoredCell<F>, (RowKey, Option<NodeId>)>, Error> {
        let mut inputs = BTreeMap::new();
        let mut admit = |key: RowKey, upstream: Option<NodeId>| -> Result<(), Error> {
            let cell = (key.entity(), key.aspect());
            if key.bundled()
                && self.disclosed_key(cell, disclosure)? == Some(key)
                && let Some(field) = project(cell.0.table(), cell.1)
            {
                state.check_producer(&self.schema, key)?;
                // An output may also be in a range. Keep its producer.
                let (_, prior) = inputs.entry((cell.0, field)).or_insert((key, None));
                *prior = upstream.or(*prior);
            }
            Ok(())
        };
        // A required output can be disclosed but have no application field.
        // Keep its reads at the same visible depth.
        let mut pending = vec![node];
        let mut visited = std::collections::BTreeSet::new();
        while let Some(node) = pending.pop() {
            if !visited.insert(node) {
                continue;
            }
            for read in state.graph.explain(node).map_err(signal)?.readings {
                match read {
                    Reading::Node { node, .. } => {
                        if let Some(key) = state.output_of(node) {
                            if project(key.entity().table(), key.aspect()).is_none()
                                && self.disclosed_key((key.entity(), key.aspect()), disclosure)?
                                    == Some(key)
                            {
                                state.check_producer(&self.schema, key)?;
                                pending.push(node);
                            } else {
                                admit(key, Some(node))?;
                            }
                        }
                    }
                    Reading::Row { key, .. } => admit(key, None)?,
                    // An index lane is no program field. The rows a probe found
                    // are explained by the reads of them.
                    Reading::Region { .. } => {}
                    Reading::Range {
                        low, high, part, ..
                    } => {
                        // Cluster scans record the aspect in part. System
                        // ranges (e.g. placement edges) name no program field.
                        if let Some(part) = part.filter(|p| p.bundled()) {
                            for (entity, _) in
                                self.aspect_rows(part.aspect(), Some(part.cluster()))?
                            {
                                if let Some(key) =
                                    self.disclosed_key((entity, part.aspect()), disclosure)?
                                    && (low..=high).contains(&key)
                                {
                                    admit(key, None)?;
                                }
                            }
                        }
                    }
                }
            }
        }
        Ok(inputs)
    }

    fn has_children(&self, writer: RowKey) -> bool {
        let declared = self.schema.producer(writer.aspect());
        declared.is_some_and(|(_, declared)| declared.has_children())
    }

    /// The nodes that decided the settled `row`: the one that emitted it and
    /// every node that led to it, up to the root of `writer`'s producer.
    fn ancestry_of(
        &self,
        state: &DerivedState,
        known: &mut Ancestries,
        row: RowKey,
        writer: RowKey,
    ) -> Result<Vec<NodeId>, Error> {
        let Some((decl, _)) = self.schema.producer(writer.aspect()) else {
            return Ok(Vec::new());
        };
        let (subject, id) = (writer.entity(), row.entity());
        let ancestry = match known.entry((decl, subject)) {
            std::collections::btree_map::Entry::Occupied(found) => found.into_mut(),
            std::collections::btree_map::Entry::Vacant(at) => {
                at.insert(Ancestry::of(state, decl, subject)?)
            }
        };
        let own_key = ownership(subject, writer.aspect()).with_item(id);
        let owned = self.rows().get(&own_key)?;
        let owned = owned.ok_or(Error::Corrupt("settled row without its owner"))?;
        let local = (id.table().get(), OwnershipRow::decode(owned.cell())?.key);
        let root = state.node_of(Target::root(decl, subject));
        let mut next = ancestry.emitters.get(&local).copied().or(root);
        let mut nodes = Vec::new();
        while let Some(node) = next {
            nodes.push(node);
            let target = state.target_of(node);
            next = target.and_then(|t| ancestry.parents.get(&t).copied());
        }
        Ok(nodes)
    }

    pub(super) fn explain_reads<F: Copy + Ord>(
        &self,
        state: &DerivedState,
        reads: &Reads,
        (root, key): (StoredCell<F>, RowKey),
        budget: CausalBudget,
        disclosure: &Disclosure<'_>,
        project: &dyn Fn(TableId, SchemaAspectId) -> Option<F>,
    ) -> Result<Option<DerivedCauseTree<F>>, Error> {
        let mut ancestries = Ancestries::new();
        let producer = |key: RowKey| {
            let (decl, _) = self.schema.producer(key.aspect())?;
            state.node_of(Target::root(decl, key.entity()))
        };
        let reader = |row: RowKey, writer: Option<RowKey>| {
            let node = producer(writer.unwrap_or(row))?;
            Some(match writer {
                Some(writer) if self.has_children(writer) => Reader::Settled { row, writer },
                _ => Reader::Signal(node),
            })
        };
        let writer = self.writer(key, disclosure)?;
        let node = if reads.contains_key(&key) {
            Some(Reader::Memo(key))
        } else {
            reader(key, writer)
        };
        let Some(node) = node else { return Ok(None) };
        let mut leaves = BTreeMap::new();
        let mut persisted = writer.is_some();
        let mut tree = DerivedCauseTree::walk(root, node, budget, |at| {
            let mut inputs = BTreeMap::new();
            let mut signals = Vec::new();
            match at {
                Reader::Signal(n) => signals.push(n),
                Reader::Settled { row, writer } => {
                    signals = self.ancestry_of(state, &mut ancestries, row, writer)?;
                }
                Reader::Memo(out) => {
                    persisted = true;
                    for &(key, child) in reads.get(&out).into_iter().flatten() {
                        state.check_producer(&self.schema, key)?;
                        if child && !reads.contains_key(&key) {
                            continue;
                        }
                        let w = (!child)
                            .then(|| self.writer(key, disclosure))
                            .transpose()?
                            .flatten();
                        let next = if child {
                            Some(Reader::Memo(key))
                        } else {
                            reader(key, w)
                        };
                        if let Some(field) = project(key.entity().table(), key.aspect()) {
                            let cell = (key.entity(), field);
                            if next.is_none() && !self.schema.emitted(key.entity().table()) {
                                leaves.insert(cell, key);
                            }
                            inputs.insert(cell, next);
                        } else if !child {
                            match next {
                                Some(Reader::Settled { row, writer }) => signals.extend(
                                    self.ancestry_of(state, &mut ancestries, row, writer)?,
                                ),
                                Some(Reader::Signal(node)) => signals.push(node),
                                _ => {}
                            }
                        }
                    }
                }
            }
            for n in signals {
                for (cell, (key, upstream)) in self.dependencies(state, n, disclosure, project)? {
                    let next = if let Some(writer) = self.writer(key, disclosure)? {
                        persisted = true;
                        reader(key, Some(writer))
                    } else {
                        upstream.map(Reader::Signal)
                    };
                    if next.is_none()
                        && self.schema.producer(key.aspect()).is_none()
                        && !self.schema.emitted(key.entity().table())
                    {
                        leaves.insert(cell, key);
                    }
                    inputs.insert(cell, next);
                }
            }
            Ok(inputs)
        })?;
        if persisted && self.commit_meta()?.is_some() {
            for (_, input) in &tree.edges {
                if let Some(key) = leaves.get(input)
                    && let Some(commit) = self.why_changed(key.entity(), key.aspect(), 1)?.first()
                    && self.revision(*commit)?.commit_meta()?.is_some()
                {
                    tree.commits.push((*input, *commit));
                }
            }
        }
        Ok(Some(tree))
    }
}
