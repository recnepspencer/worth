//! Plan a cold settlement from recorded reads. Only the forward cone of
//! the edit can invalidate other readers. An upstream input pulled in to
//! justify one of those records does not pull in its other consumers.
use super::advance::{advance_marking, declare_for, is_directory, output_key};
use super::fault::signal;
use super::parts::ColdParts;
use super::persist::{DerivedParts, Settled};
use super::postings::Postings;
use super::state::{DerivedState, Target};
use crate::pages::Pages;
use crate::rows::{directory_key, DirectoryRow, RowChange, RowKey, RowSpace, Scope};
use crate::schema::Schema;
use crate::Error;
use std::collections::{BTreeMap, BTreeSet};
use worth_id::{usize_to_u64, EntityId, SchemaAspectId};
use worth_signal::{NodeId, SettledRead};

pub(super) fn output(schema: &Schema, rows: &RowSpace, target: Target) -> Result<RowKey, Error> {
    let decl = schema.numbered(target.0)?;
    if schema.derived_table(decl)? != target.1.table() {
        return Err(Error::Schema("derived target table"));
    }
    let place = rows
        .get(&directory_key(target.1))?
        .ok_or(Error::Corrupt("missing derived subject"))?;
    output_key(
        schema,
        rows,
        decl,
        DirectoryRow::decode(place.cell())?,
        target.1,
    )
}

#[derive(Clone)]
pub(super) struct Subset {
    parts: ColdParts,
    rows: RowSpace,
    pub(super) index: Postings,
    pub(super) loaded: BTreeMap<Target, Settled>,
    reached: BTreeSet<Target>,
}

impl ColdParts {
    pub(super) fn subset(
        &self,
        schema: &Schema,
        rows: (&RowSpace, &RowSpace),
        changes: &[RowChange],
        pages: &Pages,
    ) -> Result<DerivedState, Error> {
        let mut subset = Subset {
            parts: self.clone(),
            rows: rows.0.clone(),
            index: self.indexed(schema, rows.0, pages)?,
            loaded: BTreeMap::new(),
            reached: BTreeSet::new(),
        };
        subset.seed(schema, rows, &changes.iter().collect::<Vec<_>>())?;
        Box::new(subset).hydrate(schema)
    }
}

impl Subset {
    fn seed(
        &mut self,
        schema: &Schema,
        rows: (&RowSpace, &RowSpace),
        changes: &[&RowChange],
    ) -> Result<(), Error> {
        // The same law drives a live invalidation and cold admission.
        // Include its downstream cone before advancing this phase.
        let next = rows.1;
        let mut pending = Vec::new();
        let inherited = super::crossings::inherited_moves(schema, changes, |key, into| {
            self.index.readers(key, into)
        })?;
        if !self.index.regions.is_empty() {
            for change in super::crossings::crossings(schema, rows, changes, &inherited)? {
                (self.index.regions).crossed(&change, |(target, _), _| pending.push(*target))?;
            }
        }
        let mut declared = BTreeSet::from_iter(inherited);
        for change in changes {
            let key = change.key;
            self.index.readers(key, &mut pending)?;
            if is_directory(&key) {
                let mut targets = Vec::new();
                declare_for(schema, key.entity(), &mut targets)?;
                if change.before.is_some() && self.rows.get(&key)?.is_some() {
                    pending.extend(&targets);
                }
                if change.after.is_some() {
                    declared.extend(targets);
                }
            } else {
                for (target, decl) in super::advance::replacements(schema, change) {
                    if self.parts.tree.get(&target)?.is_some() {
                        pending.push(target);
                    }
                    if decl.rank_input().is_some() && change.after.is_some() {
                        declared.insert(target);
                    }
                }
            }
        }
        if !declared.is_empty() {
            for target in declared {
                if next.get(&directory_key(target.1))?.is_none() {
                    continue;
                }
                let key = output(schema, next, target)?;
                self.index.readers(key, &mut pending)?;
                // A small rank partition is already resident in the inline
                // leaf. Bind its predecessor stages before the first scan.
                if key.scope() == Scope::Volatile
                    && self.parts.tree.len() <= super::postings::INLINE
                {
                    let low = RowKey::rank_key(key.cluster(), target.1.table(), key.aspect(), 0);
                    let mut earlier = BTreeSet::new();
                    self.index.demanded(low, key, None, &mut earlier)?;
                    let mut inputs = Vec::new();
                    for (_, subject) in earlier {
                        declare_for(schema, subject, &mut inputs)?;
                    }
                    self.load(inputs)?;
                }
                if let Some(owner) = self.index.owners.get(&key)? {
                    pending.push(*owner);
                }
            }
        }
        while let Some(target) = pending.pop() {
            if self.reached.insert(target) {
                self.index
                    .readers(output(schema, &self.rows, target)?, &mut pending)?;
            }
        }
        self.load(self.reached.iter().copied().collect())
    }

    fn load(&mut self, mut pending: Vec<Target>) -> Result<(), Error> {
        while let Some(target) = pending.pop() {
            if let std::collections::btree_map::Entry::Vacant(slot) = self.loaded.entry(target) {
                let settled = self
                    .parts
                    .tree
                    .get(&target)?
                    .ok_or(Error::Corrupt("missing derived target"))?
                    .load()?;
                pending.extend(settled.inputs());
                slot.insert(settled);
            }
        }
        Ok(())
    }

    fn hydrate(self: Box<Self>, schema: &Schema) -> Result<DerivedState, Error> {
        let parts = DerivedParts {
            revision: self.parts.revision,
            nodes: self
                .loaded
                .iter()
                .map(|(t, s)| (*t, Some(s.clone())))
                .collect(),
        };
        let mut state = DerivedState::hydrated(schema, &self.rows, &parts)?;
        state.graph.track_unbound_producers();
        state.footprints = self.parts.footprints.clone();
        state.subset = Some(self);
        Ok(state)
    }
}

impl DerivedState {
    pub(crate) fn loaded_targets(&self) -> u64 {
        let Some(subset) = &self.subset else {
            return 0;
        };
        if !self.schema.has_witnessed_rows() {
            return usize_to_u64(subset.loaded.len());
        }
        // A witnessed output loads the inputs of rows its writer may not
        // see: count only what the writer's own outputs rest on.
        let mut pending: Vec<_> = subset.reached.iter().copied().collect();
        let mut own = BTreeSet::new();
        while let Some(target) = pending.pop() {
            if !self.witnesses(target)
                && let Some(settled) = subset.loaded.get(&target)
                && own.insert(target)
            {
                pending.extend(settled.inputs());
            }
        }
        usize_to_u64(own.len())
    }

    /// Emissions can reach readers outside the authored cone. Extend
    /// the private graph at the previous phase, preserving any earlier
    /// results and declarations (including removals) in this transaction.
    pub(crate) fn admit_outputs(
        &mut self,
        schema: &Schema,
        (before, after): (&RowSpace, &RowSpace),
        (prior, outputs): (&[RowChange], &[&RowChange]),
        clock: u64,
        observes: &dyn Fn(EntityId, SchemaAspectId) -> Result<bool, Error>,
    ) -> Result<(), Error> {
        let Some(mut subset) = self.subset.take() else {
            return Ok(());
        };
        let count = subset.loaded.len();
        subset.seed(schema, (before, after), outputs)?;
        if count != subset.loaded.len() {
            // A staged graph can still have pending buckets after a reader
            // has accepted its rank. Keep the accepted values and declare
            // the pending nodes from the export at this phase. Replaying
            // earlier writes would run those readers against later roots.
            if self.has_unsettled() && !schema.staged_indexes() {
                let rows = subset.rows.clone();
                *self = advance_marking(
                    subset.hydrate(schema)?,
                    schema,
                    &rows,
                    prior,
                    clock,
                    observes,
                )?
                .0;
                return Ok(());
            }
            self.extend_at(schema, before, &subset)?;
        }
        self.graph.track_unbound_producers();
        self.subset = Some(subset);
        Ok(())
    }

    fn extend_at(
        &mut self,
        schema: &Schema,
        before: &RowSpace,
        subset: &Subset,
    ) -> Result<(), Error> {
        let mut parts = self.export();
        parts.nodes.extend(
            subset
                .loaded
                .iter()
                .filter(|&(t, _)| {
                    self.node_of(*t).is_none()
                        && !self.deferred.contains_key(t)
                        && !self.changed_targets.contains(t)
                })
                .map(|(t, s)| (*t, Some(s.clone()))),
        );
        parts.nodes.sort_unstable_by_key(|(t, _)| *t);
        let mut expanded = Self::hydrated(schema, before, &parts)?;
        expanded.footprints = self.footprints.clone();
        // Expansion can resume the same DAG frontier. Its hold belongs to
        // this dispatch, independent of the graph's new node numbers.
        expanded.held = std::mem::take(&mut self.held);
        expanded.changed_targets = std::mem::take(&mut self.changed_targets);
        *self = expanded;
        Ok(())
    }

    /// A changed pointer or scan can demand outputs absent from the old
    /// read graph. Admit those inputs at the same original revision and
    /// replay the private phases before fencing or exposing any result.
    /// With no replay log, report the miss only. A speculative worker
    /// stops here and leaves hydration to the canonical frontier.
    pub(crate) fn expand(
        &mut self,
        schema: &Schema,
        replay: Option<&[RowChange]>,
        accepted: Option<&RowSpace>,
        nodes: &[NodeId],
        clock: u64,
        observes: &dyn Fn(EntityId, SchemaAspectId) -> Result<bool, Error>,
    ) -> Result<bool, Error> {
        let Some(mut subset) = self.subset.take() else {
            return Ok(false);
        };
        let mut wanted = BTreeSet::new();
        for key in self.graph.take_unbound_producers() {
            if let Some(target) = subset.index.owners.get(&key)? {
                wanted.insert(*target);
            }
        }
        for &node in nodes {
            for read in self.graph.recorded_reads(node).map_err(signal)? {
                match read {
                    SettledRead::Row { key, .. }
                        if key.bundled() && schema.produces(key.aspect()) =>
                    {
                        if let Some(target) = subset.index.owners.get(&key)? {
                            wanted.insert(*target);
                        }
                    }
                    SettledRead::Range {
                        low, high, part, ..
                    } if low.scope() == Scope::Volatile
                        || part.is_none_or(|p| schema.produces(p.aspect())) =>
                    {
                        subset.index.demanded(low, high, part, &mut wanted)?;
                    }
                    SettledRead::Row { .. }
                    | SettledRead::Range { .. }
                    | SettledRead::Region { .. }
                    | SettledRead::Node { .. } => {}
                }
            }
        }
        let needed = wanted
            .iter()
            .any(|target| !subset.loaded.contains_key(target));
        let Some(changes) = replay.filter(|_| needed) else {
            self.graph.track_unbound_producers();
            self.subset = Some(subset);
            return Ok(needed);
        };
        subset.load(wanted.into_iter().collect())?;
        if let Some(head) = accepted {
            // Preserve the accepted prefix and rebind only the uncommitted
            // layer. Node numbers can change, so the caller retains targets.
            self.graph.reschedule(nodes).map_err(signal)?;
            self.extend_at(schema, head, &subset)?;
            self.graph.track_unbound_producers();
            self.subset = Some(subset);
            return Ok(true);
        }
        subset.parts.footprints = self.footprints.clone();
        let rows = subset.rows.clone();
        *self = advance_marking(
            subset.hydrate(schema)?,
            schema,
            &rows,
            changes,
            clock,
            observes,
        )?
        .0;
        Ok(true)
    }
}
