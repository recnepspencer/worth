//! Dynamic keyed child node lifecycle: parent nodes publish child membership
//! (`key -> payload`), and each child becomes its own tracked `worth-signal`
//! node that invalidates, cuts off, persists, and retires independently.
use std::collections::BTreeMap;

use worth_id::EntityId;
use worth_signal::{Batch, NodeId};
use worth_value::InlineBytes;

use super::fault::signal;
use super::state::DerivedState;
use super::target::Target;
use crate::rows::{RowSpace, StoredCell};
use crate::schema::{Emissions, Local, Schema};
use crate::Error;

/// A witnessed row owned by a removed child node, to retire before materializing
/// the surviving nodes of the current wave.
pub(crate) struct RetiredChildRow {
    pub(crate) decl: u32,
    pub(crate) subject: EntityId,
    pub(crate) local: Local,
    pub(crate) fields: BTreeMap<u32, StoredCell>,
}

impl DerivedState {
    /// Reads the previously settled children map of `target`, either from the
    /// current commit's in-flight cache or from the backing paged head.
    fn previous_children(
        &self,
        target: Target,
    ) -> Result<BTreeMap<InlineBytes, InlineBytes>, Error> {
        if let Some(children) = self.prior_children.get(&target) {
            return Ok(children.clone());
        }
        let Some(settled) = self.backing_settled(target)? else {
            return Ok(BTreeMap::new());
        };
        Ok(match &settled.value {
            Ok((_, emitted)) => emitted.children.clone(),
            Err(_) => BTreeMap::new(),
        })
    }

    /// Reads the previously settled emitted rows of child `target` in O(1),
    /// updating the in-flight cache with `next_rows`.
    pub(crate) fn swap_prior_rows(
        &mut self,
        target: Target,
        next_rows: BTreeMap<Local, BTreeMap<u32, StoredCell>>,
    ) -> Result<BTreeMap<Local, BTreeMap<u32, StoredCell>>, Error> {
        let prev = match self.prior_rows.get(&target) {
            Some(rows) => rows.clone(),
            None => match self.backing_settled(target)? {
                Some(settled) => match &settled.value {
                    Ok((_, emitted)) => emitted.rows.clone(),
                    Err(_) => BTreeMap::new(),
                },
                None => BTreeMap::new(),
            },
        };
        self.prior_rows.insert(target, next_rows);
        Ok(prev)
    }

    fn backing_settled(&self, target: Target) -> Result<Option<super::persist::Settled>, Error> {
        let loaded = self.backing.as_ref().and_then(|b| b.loaded.get(&target));
        if let Some(settled) = loaded {
            return Ok(Some(settled.clone()));
        }
        let Some(head) = &self.settled_head else {
            return Ok(None);
        };
        head.get(&target)?.map(|part| part.load()).transpose()
    }

    /// How many reads the evaluation of child `node` merely repeated: all of
    /// them when it ran for the same payload over the very row versions its
    /// settled record names, none when any input of its own had moved.
    pub(super) fn repeated_reads(&self, target: Target, node: NodeId) -> u64 {
        let Ok(prior) = self.backing_settled(target) else {
            // An unread page makes the count unavailable, never the commit.
            self.schema.stats_unavailable();
            return 0;
        };
        let (Some(prior), Ok(reads)) = (prior, self.graph.recorded_reads(node)) else {
            return 0;
        };
        let same = prior.child == self.child_spec(node)
            && reads
                .map(|read| self.recorded(&read))
                .eq(prior.reads.iter().cloned().map(Some));
        if same {
            worth_id::usize_to_u64(prior.reads.len())
        } else {
            0
        }
    }

    /// Every row the keyed children of `root` emit, or `None` while any
    /// node of it is unsettled.
    pub(crate) fn child_rows(&self, root: Target) -> Result<Option<Emissions>, Error> {
        let (mut nodes, mut all) = (Vec::new(), Emissions::default());
        self.nodes_of_entity(root.0, root.1, &mut nodes);
        for node in nodes {
            let current = self.graph.is_current(node).map_err(signal)?;
            let Some(Ok((_, emitted))) = self.graph.peek(node).map_err(signal)?.filter(|_| current)
            else {
                return Ok(None);
            };
            let rows = emitted.rows.iter().map(|(k, v)| (k.clone(), v.clone()));
            all.rows.extend(rows);
        }
        Ok(Some(all))
    }

    fn current_or_backing_emissions(&self, target: Target) -> Result<Option<Emissions>, Error> {
        if let Some(node) = self.node_of(target)
            && let Some(Ok((_, emitted))) = self.graph.peek(node).map_err(signal)?
        {
            return Ok(Some(emitted.clone()));
        }
        Ok(self.backing_settled(target)?.and_then(|s| match &s.value {
            Ok((_, emitted)) => Some(emitted.clone()),
            Err(_) => None,
        }))
    }

    /// Reconciles dynamic child nodes spawned or dropped by `settled` nodes.
    /// Unchanged `(key, payload)` children are left completely untouched.
    pub(crate) fn reconcile_children(
        &mut self,
        schema: &Schema,
        rows: &RowSpace,
        settled: &[NodeId],
        entered: &mut Option<Vec<NodeId>>,
        stamp: worth_id::Stamp,
    ) -> Result<(Vec<RetiredChildRow>, bool), Error> {
        let mut to_remove: Vec<Target> = Vec::new();
        let mut to_replace: Vec<(Target, InlineBytes, InlineBytes)> = Vec::new();
        let mut to_add: Vec<(Target, InlineBytes, InlineBytes)> = Vec::new();
        for &node in settled {
            let Some(parent) = self.target_of(node) else {
                continue;
            };
            let decl = schema.numbered(parent.0)?;
            if !decl.has_children() {
                continue;
            }
            let next = match self.graph.peek(node).map_err(signal)? {
                Some(Ok((_, emitted))) => emitted.children.clone(),
                _ => BTreeMap::new(),
            };
            let prev = self.previous_children(parent)?;
            if prev == next {
                continue;
            }
            self.prior_children.insert(parent, next.clone());
            let child_depth = parent.depth().saturating_add(1);
            for (key, prev_payload) in &prev {
                let target = Target::slot(parent.0, parent.1, child_depth, key.as_bytes());
                match next.get(key) {
                    None => to_remove.push(target),
                    Some(next_payload) if next_payload != prev_payload => {
                        to_replace.push((target, key.clone(), next_payload.clone()));
                    }
                    Some(_) => {}
                }
            }
            for (key, next_payload) in &next {
                if !prev.contains_key(key) {
                    let target = Target::slot(parent.0, parent.1, child_depth, key.as_bytes());
                    to_add.push((target, key.clone(), next_payload.clone()));
                }
            }
        }
        if to_remove.is_empty() && to_replace.is_empty() && to_add.is_empty() {
            return Ok((Vec::new(), false));
        }
        let mut retired = Vec::new();
        let mut batch = Batch::new();
        let mut forgotten = Vec::new();
        let mut removed_any = false;
        // Recursively remove dropped children and collect their witnessed rows.
        while let Some(target) = to_remove.pop() {
            let emitted = self.current_or_backing_emissions(target)?;
            let sub_children = self
                .prior_children
                .remove(&target)
                .or_else(|| emitted.as_ref().map(|e| e.children.clone()))
                .unwrap_or_default();
            let sub_depth = target.depth().saturating_add(1);
            for key in sub_children.keys() {
                to_remove.push(Target::slot(target.0, target.1, sub_depth, key.as_bytes()));
            }
            let owned_rows = self
                .prior_rows
                .remove(&target)
                .or_else(|| emitted.map(|e| e.rows))
                .unwrap_or_default();
            for (local, fields) in owned_rows {
                retired.push(RetiredChildRow {
                    decl: target.0,
                    subject: target.1,
                    local,
                    fields,
                });
            }
            if let Some(node) = self.node_of(target) {
                batch.remove(node);
                forgotten.push(node);
                removed_any = true;
            }
            if self.deferred.contains_key(&target) {
                std::sync::Arc::make_mut(&mut self.deferred).remove(&target);
            }
            self.touch(target);
        }
        // Preserve prior sub-children/rows of replaced children before removing their old nodes.
        for (target, _, _) in &to_replace {
            let emitted = self.current_or_backing_emissions(*target)?;
            if let Some(emitted) = emitted {
                self.prior_children
                    .entry(*target)
                    .or_insert(emitted.children);
                self.prior_rows.entry(*target).or_insert(emitted.rows);
            }
            if let Some(node) = self.node_of(*target) {
                batch.remove(node);
                forgotten.push(node);
                removed_any = true;
            }
        }
        if removed_any {
            self.graph.commit(stamp, batch).map_err(signal)?;
            for node in forgotten {
                self.forget(node);
            }
        }
        for (target, key, payload) in to_replace.into_iter().chain(to_add) {
            let node = self.declare_child(schema, rows, target, key, payload)?;
            if let Some(delta) = entered.as_mut() {
                delta.push(node);
            }
        }
        Ok((retired, removed_any))
    }
}
