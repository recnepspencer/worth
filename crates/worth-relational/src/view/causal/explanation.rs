//! Ordinary and persisted outputs share the disclosed breadth-first walk.
use super::{
    CausalBudget, DerivedCauseTree, DerivedState, Disclosure, Error, NodeId, ReadView, Reads,
    RowKey, SchemaAspectId, StoredCell, TableId,
};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
enum Reader {
    Signal(NodeId),
    Memo(RowKey),
}

use super::{signal, Reading};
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

    pub(super) fn explain_reads<F: Copy + Ord>(
        &self,
        state: &DerivedState,
        reads: &Reads,
        (root, key): (StoredCell<F>, RowKey),
        budget: CausalBudget,
        disclosure: &Disclosure<'_>,
        project: &dyn Fn(TableId, SchemaAspectId) -> Option<F>,
    ) -> Result<Option<DerivedCauseTree<F>>, Error> {
        let producer_nodes = |target_key: RowKey, writer_key: Option<RowKey>| -> Vec<NodeId> {
            let key = writer_key.unwrap_or(target_key);
            let Some((decl, declared)) = self.schema.producer(key.aspect()) else {
                return Vec::new();
            };
            let mut found = Vec::new();
            if let Some(node) = state.node_of(crate::derived::Target::root(decl, key.entity())) {
                found.push(node);
            }
            if writer_key.is_some() && declared.has_children() {
                let row_id = target_key.entity();
                let own_key = crate::rows::ownership(key.entity(), key.aspect()).with_item(row_id);
                if let Ok(Some(atom)) = self.rows().get(&own_key)
                    && let Ok(owned) = crate::rows::OwnershipRow::decode(atom.cell())
                {
                    let local = (row_id.table().get(), owned.key);
                    let mut all = Vec::new();
                    state.nodes_of_entity(decl, key.entity(), &mut all);
                    let mut matched_children = Vec::new();
                    for node in &all {
                        if let Some(t) = state.target_of(*node)
                            && t.is_child()
                            && let Ok(Some(Ok((_, emitted)))) = state.graph.peek(*node)
                            && emitted.rows.contains_key(&local)
                        {
                            found.push(*node);
                            if let Some((ckey, _)) = state.child_spec(*node) {
                                matched_children.push(ckey);
                            }
                        }
                    }
                    // Include parent child node(s) (e.g. `Decide` spawning `Detail`).
                    for node in &all {
                        if let Some(t) = state.target_of(*node)
                            && t.is_child()
                            && let Ok(Some(Ok((_, emitted)))) = state.graph.peek(*node)
                            && matched_children
                                .iter()
                                .any(|ckey| emitted.children.contains_key(ckey))
                        {
                            found.push(*node);
                        }
                    }
                }
            }
            found
        };
        let producer = |key: RowKey| {
            let (decl, _) = self.schema.producer(key.aspect())?;
            state
                .node_of(crate::derived::Target::root(decl, key.entity()))
                .map(Reader::Signal)
        };
        let writer = self.writer(key, disclosure)?;
        let initial_extra = if reads.contains_key(&key) {
            Vec::new()
        } else {
            producer_nodes(key, writer)
        };
        let node = if reads.contains_key(&key) {
            Some(Reader::Memo(key))
        } else {
            initial_extra.first().copied().map(Reader::Signal)
        };
        let Some(node) = node else { return Ok(None) };
        let mut leaves = BTreeMap::new();
        let mut persisted = writer.is_some();
        let mut tree = DerivedCauseTree::walk(root, node, budget, |reader| {
            let mut inputs = BTreeMap::new();
            let mut signals = Vec::new();
            match reader {
                Reader::Signal(n) => {
                    signals.push(n);
                    if initial_extra.first() == Some(&n) {
                        signals.extend(initial_extra.iter().skip(1).copied());
                    }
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
                            producer(w.unwrap_or(key))
                        };
                        if let Some(field) = project(key.entity().table(), key.aspect()) {
                            let cell = (key.entity(), field);
                            if next.is_none() && !self.schema.emitted(key.entity().table()) {
                                leaves.insert(cell, key);
                            }
                            inputs.insert(cell, next);
                        } else if !child {
                            signals.extend(producer_nodes(key, w));
                        }
                    }
                }
            }
            for n in signals {
                for (cell, (key, upstream)) in self.dependencies(state, n, disclosure, project)? {
                    let next = if let Some(writer) = self.writer(key, disclosure)? {
                        persisted = true;
                        producer(writer)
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
