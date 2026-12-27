//! Demand-driven hydration backed by one paged [`BranchDerived`].
//! Forward cones are walked exclusively through `worth-signal`'s
//! [`extend_cone_with_store`] over [`PagedEdgeStore`].
use std::collections::{BTreeMap, BTreeSet};

use worth_id::{usize_to_u64, EntityId, SchemaAspectId};
use worth_signal::{extend_cone_with_store, EdgeSeed, EdgeStore, NodeId, SettledRead};

use super::advance::{advance_marking, declare_for, is_directory, output, replacements};
use super::fault::signal;
use super::heads::BranchDerived;
use super::persist::{DerivedParts, Settled};
use super::state::{DerivedState, Target};
use crate::regions::RowRegions;
use crate::rows::{directory_key, RowChange, RowKey, RowSpace, Scope};
use crate::schema::{Order, Schema};
use crate::Error;

const SMALL_RANK_PARTITION: usize = 8;

#[derive(Clone)]
pub(super) struct Backing {
    pub(super) head: BranchDerived,
    rows: RowSpace,
    pub(super) loaded: BTreeMap<Target, Settled>,
    reached: BTreeSet<Target>,
    seed_visits: u64,
}

impl BranchDerived {
    /// Opens a working settlement graph containing only the forward cone of
    /// `changes`, walked via `worth-signal::extend_cone_with_store`.
    pub(super) fn open_for_changes(
        &self,
        schema: &Schema,
        rows: (&RowSpace, &RowSpace),
        changes: &[RowChange],
    ) -> Result<DerivedState, Error> {
        let mut backing = Backing {
            head: self.clone(),
            rows: rows.0.clone(),
            loaded: BTreeMap::new(),
            reached: BTreeSet::new(),
            seed_visits: 0,
        };
        let refs: Vec<_> = changes.iter().collect();
        backing.seed(schema, rows, &refs)?;
        Box::new(backing).hydrate(schema)
    }
}

impl Backing {
    fn seed(
        &mut self,
        schema: &Schema,
        rows: (&RowSpace, &RowSpace),
        changes: &[&RowChange],
    ) -> Result<(), Error> {
        let next = rows.1;
        let mut seeds: Vec<EdgeSeed<RowKey, Target, RowRegions>> = Vec::new();
        let inherited = super::crossings::inherited_moves(schema, changes, |key, into| {
            (self.head.edges).readers_of_row(&key, &mut |target| into.push(target))
        })?;
        if !self.head.edges.regions.is_empty() {
            for crossing in super::crossings::crossings(schema, rows, changes, &inherited)? {
                seeds.push(EdgeSeed::Region(crossing));
            }
        }
        let mut declared = BTreeSet::from_iter(inherited);
        for change in changes {
            let key = change.key;
            seeds.push(EdgeSeed::Row(key));
            if is_directory(&key) {
                let mut targets = Vec::new();
                declare_for(schema, key.entity(), &mut targets)?;
                if change.before.is_some() && self.rows.get(&key)?.is_some() {
                    seeds.extend(targets.iter().copied().map(EdgeSeed::Reader));
                    if change.after.is_none() {
                        for &target in &targets {
                            let range = Target::children_range(target.0, target.1);
                            self.head.tree.visit(
                                range,
                                |_| true,
                                |child, _| {
                                    seeds.push(EdgeSeed::Reader(*child));
                                },
                            )?;
                        }
                    }
                }
                if change.after.is_some() {
                    declared.extend(targets);
                }
            } else {
                for (target, decl) in replacements(schema, change) {
                    if self.head.tree.get(&target)?.is_some() {
                        seeds.push(EdgeSeed::Reader(target));
                    }
                    if decl.rank_input().is_some() && change.after.is_some() {
                        declared.insert(target);
                    }
                }
            }
        }
        for target in declared {
            if next.get(&directory_key(target.1))?.is_none() {
                continue;
            }
            let key = output(schema, next, target)?;
            seeds.push(EdgeSeed::Row(key));
            self.bind_earlier(schema, key)?;
            if let Some(owner) = self.head.edges.owners.get(&key)? {
                seeds.push(EdgeSeed::Reader(*owner));
            }
        }
        let prior_rows = &self.rows;
        let impact = extend_cone_with_store(
            &self.head.edges,
            &seeds,
            &mut self.reached,
            None,
            |target| output(schema, prior_rows, *target).map(Some),
        )?;
        // The cone walk already excluded readers reached by earlier stages.
        let readers: Vec<_> = impact
            .readers
            .into_iter()
            .map(|(_, target)| target)
            .collect();
        self.bind_prefixes(schema, next, &readers)?;
        self.seed_visits += usize_to_u64(readers.len());
        self.load(readers)
    }

    /// A woken ranked reader may scan a prefix it never read before.
    fn bind_prefixes(
        &mut self,
        schema: &Schema,
        rows: &RowSpace,
        readers: &[Target],
    ) -> Result<(), Error> {
        if self.head.tree.len() > SMALL_RANK_PARTITION {
            return Ok(());
        }
        let mut subjects = BTreeSet::new();
        for target in readers {
            if matches!(schema.numbered(target.0)?.order, Order::Ranked { .. })
                && rows.get(&directory_key(target.1))?.is_some()
            {
                subjects.insert(target.1);
            }
        }
        for subject in subjects {
            let mut targets = Vec::new();
            declare_for(schema, subject, &mut targets)?;
            for target in targets {
                if schema.numbered(target.0)?.rank_input().is_some() {
                    self.bind_earlier(schema, output(schema, rows, target)?)?;
                }
            }
        }
        Ok(())
    }

    /// Loads every output of a small partition ranked before posting `key`,
    /// so the first scan of that prefix finds it whole and runs once.
    fn bind_earlier(&mut self, schema: &Schema, key: RowKey) -> Result<(), Error> {
        if key.scope() != Scope::Volatile || self.head.tree.len() > SMALL_RANK_PARTITION {
            return Ok(());
        }
        let low = RowKey::rank_key(key.cluster(), key.entity().table(), key.aspect(), 0);
        let mut earlier = BTreeSet::new();
        self.head.edges.demanded(low, key, None, &mut earlier)?;
        let mut inputs = Vec::new();
        for Target(_, subject, _) in earlier {
            declare_for(schema, subject, &mut inputs)?;
        }
        self.load(inputs)
    }

    fn load(&mut self, mut pending: Vec<Target>) -> Result<(), Error> {
        while let Some(target) = pending.pop() {
            if let std::collections::btree_map::Entry::Vacant(slot) = self.loaded.entry(target) {
                let settled = self
                    .head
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
            revision: self.head.revision,
            nodes: self
                .loaded
                .iter()
                .map(|(t, s)| (*t, Some(s.clone())))
                .collect(),
            child_specs: BTreeMap::new(),
        };
        let mut state = DerivedState::hydrated(schema, &self.rows, &parts)?;
        state.graph.track_unbound_producers();
        state.footprints = self.head.footprints.clone();
        state.settled_head = Some(self.head.tree.clone());
        state.backing = Some(self);
        Ok(state)
    }
}

impl DerivedState {
    pub(crate) fn seed_visits(&self) -> u64 {
        self.backing.as_ref().map_or(0, |b| b.seed_visits)
    }

    pub(crate) fn loaded_targets(&self) -> u64 {
        let Some(backing) = &self.backing else {
            return 0;
        };
        if !self.schema.has_witnessed_rows() {
            return usize_to_u64(backing.loaded.len());
        }
        // A witnessed output loads inputs its writer may not see: count only
        // targets reachable from the writer's own outputs.
        let mut pending: Vec<_> = backing.reached.iter().copied().collect();
        let mut own = BTreeSet::new();
        while let Some(target) = pending.pop() {
            if !self.witnesses(target)
                && let Some(settled) = backing.loaded.get(&target)
                && own.insert(target)
            {
                pending.extend(settled.inputs());
            }
        }
        usize_to_u64(own.len())
    }

    /// Extend the working graph when emissions reach readers outside the
    /// initial authored cone.
    pub(crate) fn admit_outputs(
        &mut self,
        schema: &Schema,
        (before, after): (&RowSpace, &RowSpace),
        (prior, outputs): (&[RowChange], &[&RowChange]),
        clock: u64,
        observes: &dyn Fn(EntityId, SchemaAspectId) -> Result<bool, Error>,
    ) -> Result<bool, Error> {
        let Some(mut backing) = self.backing.take() else {
            return Ok(false);
        };
        let count = backing.loaded.len();
        backing.seed(schema, (before, after), outputs)?;
        let mut rebuilt = false;
        if count != backing.loaded.len() {
            if self.has_unsettled() && !schema.staged_indexes() {
                let rows = backing.rows.clone();
                *self = advance_marking(
                    backing.hydrate(schema)?,
                    schema,
                    &rows,
                    prior,
                    clock,
                    observes,
                )?
                .0;
                return Ok(true);
            }
            self.extend_at(schema, before, &backing)?;
            rebuilt = true;
        }
        self.graph.track_unbound_producers();
        self.backing = Some(backing);
        Ok(rebuilt)
    }

    fn extend_at(
        &mut self,
        schema: &Schema,
        before: &RowSpace,
        backing: &Backing,
    ) -> Result<(), Error> {
        let mut parts = self.export();
        parts.nodes.extend(
            backing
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
        expanded.held = std::mem::take(&mut self.held);
        expanded.settled_head = self.settled_head.take();
        expanded.changed_targets = std::mem::take(&mut self.changed_targets);
        expanded.crossed_targets = std::mem::take(&mut self.crossed_targets);
        expanded.prior_children = std::mem::take(&mut self.prior_children);
        expanded.prior_rows = std::mem::take(&mut self.prior_rows);
        *self = expanded;
        Ok(())
    }

    /// Admit any outputs demanded by a changed pointer or scan that were not
    /// in the initial cone.
    pub(crate) fn expand(
        &mut self,
        schema: &Schema,
        replay: Option<&[RowChange]>,
        accepted: Option<&RowSpace>,
        nodes: &[NodeId],
        clock: u64,
        observes: &dyn Fn(EntityId, SchemaAspectId) -> Result<bool, Error>,
    ) -> Result<bool, Error> {
        let Some(mut backing) = self.backing.take() else {
            return Ok(false);
        };
        let mut wanted = BTreeSet::new();
        for key in self.graph.take_unbound_producers() {
            if let Some(target) = backing.head.edges.owners.get(&key)? {
                wanted.insert(*target);
            }
        }
        for &node in nodes {
            for read in self.graph.recorded_reads(node).map_err(signal)? {
                match read {
                    SettledRead::Row { key, .. }
                        if key.bundled() && schema.produces(key.aspect()) =>
                    {
                        if let Some(target) = backing.head.edges.owners.get(&key)? {
                            wanted.insert(*target);
                        }
                    }
                    SettledRead::Range {
                        low, high, part, ..
                    } if low.scope() == Scope::Volatile
                        || part.is_none_or(|p| schema.produces(p.aspect())) =>
                    {
                        backing.head.edges.demanded(low, high, part, &mut wanted)?;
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
            .any(|target| !backing.loaded.contains_key(target));
        let Some(changes) = replay.filter(|_| needed) else {
            self.graph.track_unbound_producers();
            self.backing = Some(backing);
            return Ok(needed);
        };
        backing.load(wanted.into_iter().collect())?;
        if let Some(head) = accepted {
            self.graph.reschedule(nodes).map_err(signal)?;
            self.extend_at(schema, head, &backing)?;
            self.graph.track_unbound_producers();
            self.backing = Some(backing);
            return Ok(true);
        }
        backing.head.footprints = self.footprints.clone();
        let rows = backing.rows.clone();
        *self = advance_marking(
            backing.hydrate(schema)?,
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
