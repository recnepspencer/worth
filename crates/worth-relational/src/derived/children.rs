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
use crate::rows::RowSpace;
use crate::schema::{Children, Emissions, EmittedRows, Fields, Local, Schema};
use crate::Error;
use worth_ptree::{Count, Edit, PTree};

/// Speculative forks share prior images until their own stage replaces one.
#[derive(Clone, Default)]
pub(super) struct Prior<T>(PTree<Target, T, Count>);

impl<T: Clone> Prior<T> {
    fn get(&self, target: Target) -> Option<T> {
        let Ok(value) = self.0.get(&target);
        value.map(|v| v.clone())
    }

    fn set(&mut self, target: Target, value: T) {
        let Ok(next) = std::mem::take(&mut self.0).edit_owned([Edit::Put(target, value)]);
        self.0 = next;
    }

    fn remove(&mut self, target: Target) -> Option<T> {
        let value = self.get(target)?;
        let Ok(next) = std::mem::take(&mut self.0).edit_owned([Edit::Remove(target)]);
        self.0 = next;
        Some(value)
    }
}

/// A witnessed row owned by a removed child node, to retire before materializing
/// the surviving nodes of the current wave.
pub(crate) struct RetiredChildRow {
    pub(crate) decl: u32,
    pub(crate) subject: EntityId,
    pub(crate) local: Local,
    pub(crate) fields: Fields,
}

/// Deltas already indexed by child address. Managed populations feed the
/// same three operations without constructing a complete parent image.
pub(crate) struct ChildDiff<R, W> {
    pub(crate) to_remove: Vec<R>,
    pub(crate) to_replace: Vec<W>,
    pub(crate) to_add: Vec<W>,
}

impl<R, W> Default for ChildDiff<R, W> {
    fn default() -> Self {
        Self {
            to_remove: Vec::new(),
            to_add: Vec::new(),
            to_replace: Vec::new(),
        }
    }
}

type Slot = (Target, InlineBytes, InlineBytes);

impl DerivedState {
    /// Reads the previously settled children map of `target`, either from the
    /// current commit's in-flight cache or from the backing paged head.
    fn previous_children(&self, target: Target) -> Result<Children, Error> {
        if let Some(children) = self.prior_children.get(target) {
            return Ok(children);
        }
        let Some(settled) = self.backing_settled(target)? else {
            return Ok(Default::default());
        };
        Ok(match &settled.value {
            Ok((_, emitted)) => emitted.children.clone(),
            Err(_) => Default::default(),
        })
    }

    /// Shares the previously settled emitted rows of child `target`,
    /// updating the in-flight cache with `next_rows`.
    pub(crate) fn swap_prior_rows(
        &mut self,
        target: Target,
        next_rows: EmittedRows,
    ) -> Result<EmittedRows, Error> {
        let prev = match self.prior_rows.get(target) {
            Some(rows) => rows,
            None => match self.backing_settled(target)? {
                Some(settled) => match &settled.value {
                    Ok((_, emitted)) => emitted.rows.clone(),
                    Err(_) => Default::default(),
                },
                None => Default::default(),
            },
        };
        self.prior_rows.set(target, next_rows);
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
        let (mut nodes, mut all) = (Vec::new(), BTreeMap::new());
        self.nodes_of_entity(root.0, root.1, &mut nodes);
        for node in nodes {
            let current = self.graph.is_current(node).map_err(signal)?;
            let Some(Ok((_, emitted))) = self.graph.peek(node).map_err(signal)?.filter(|_| current)
            else {
                return Ok(None);
            };
            let rows = emitted.rows.iter().map(|(k, v)| (k.clone(), v.clone()));
            all.extend(rows);
        }
        Ok(Some(Emissions {
            rows: all.into(),
            ..Emissions::default()
        }))
    }

    pub(crate) fn current_or_backing_emissions(
        &self,
        target: Target,
    ) -> Result<Option<Emissions>, Error> {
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
        let mut diff = ChildDiff::default();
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
                _ => Default::default(),
            };
            let prev = self.previous_children(parent)?;
            if prev == next {
                continue;
            }
            self.prior_children.set(parent, next.clone());
            let child_depth = parent.depth().saturating_add(1);
            for (key, prev_payload) in prev.iter() {
                let target = Target::slot(parent.0, parent.1, child_depth, key.as_bytes());
                match next.get(key) {
                    None => diff.to_remove.push(target),
                    Some(next_payload) if next_payload != prev_payload => {
                        diff.to_replace
                            .push((target, key.clone(), next_payload.clone()));
                    }
                    Some(_) => {}
                }
            }
            for (key, next_payload) in next.iter() {
                if !prev.contains_key(key) {
                    let target = Target::slot(parent.0, parent.1, child_depth, key.as_bytes());
                    diff.to_add
                        .push((target, key.clone(), next_payload.clone()));
                }
            }
        }
        self.apply_children(schema, rows, diff, entered, stamp)
    }

    fn apply_children(
        &mut self,
        schema: &Schema,
        rows: &RowSpace,
        diff: ChildDiff<Target, Slot>,
        entered: &mut Option<Vec<NodeId>>,
        stamp: worth_id::Stamp,
    ) -> Result<(Vec<RetiredChildRow>, bool), Error> {
        let ChildDiff {
            mut to_remove,
            to_replace,
            to_add,
        } = diff;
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
                .remove(target)
                .or_else(|| emitted.as_ref().map(|e| e.children.clone()))
                .unwrap_or_default();
            let sub_depth = target.depth().saturating_add(1);
            for key in sub_children.keys() {
                to_remove.push(Target::slot(target.0, target.1, sub_depth, key.as_bytes()));
            }
            let owned_rows = self
                .prior_rows
                .remove(target)
                .or_else(|| emitted.map(|e| e.rows))
                .unwrap_or_default();
            for (local, fields) in owned_rows.iter() {
                retired.push(RetiredChildRow {
                    decl: target.0,
                    subject: target.1,
                    local: local.clone(),
                    fields: fields.clone(),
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
                if self.prior_children.get(*target).is_none() {
                    self.prior_children.set(*target, emitted.children);
                }
                if self.prior_rows.get(*target).is_none() {
                    self.prior_rows.set(*target, emitted.rows);
                }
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
