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
        let producer = |key: RowKey| {
            let (decl, _) = self.schema.producer(key.aspect())?;
            state.node_of((decl, key.entity())).map(Reader::Signal)
        };
        let writer = self.writer(key, disclosure)?;
        let node = if reads.contains_key(&key) {
            Some(Reader::Memo(key))
        } else {
            producer(writer.unwrap_or(key))
        };
        let Some(node) = node else { return Ok(None) };
        let mut leaves = BTreeMap::new();
        let mut persisted = writer.is_some();
        let mut tree = DerivedCauseTree::walk(root, node, budget, |reader| {
            let mut inputs = BTreeMap::new();
            let mut signals = Vec::new();
            match reader {
                Reader::Signal(n) => signals.push(n),
                Reader::Memo(out) => {
                    persisted = true;
                    for &(key, child) in reads.get(&out).into_iter().flatten() {
                        state.check_producer(&self.schema, key)?;
                        if child && !reads.contains_key(&key) {
                            continue;
                        }
                        let next = if child {
                            Some(Reader::Memo(key))
                        } else {
                            producer(self.writer(key, disclosure)?.unwrap_or(key))
                        };
                        if let Some(field) = project(key.entity().table(), key.aspect()) {
                            let cell = (key.entity(), field);
                            if next.is_none() && !self.schema.emitted(key.entity().table()) {
                                leaves.insert(cell, key);
                            }
                            inputs.insert(cell, next);
                        } else if let Some(Reader::Signal(node)) = next {
                            signals.push(node);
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
