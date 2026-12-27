//! Demand-driven hydration backed by one paged [`BranchDerived`].
//! Forward cones are walked exclusively through `worth-signal`'s
//! [`extend_cone_with_store`] over [`PagedEdgeStore`].
use std::collections::{BTreeMap, BTreeSet};

use worth_id::usize_to_u64;
use worth_signal::{extend_cone_with_store, EdgeSeed, EdgeStore};

use super::advance::{declare_for, is_directory, output, replacements};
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
    pub(super) rows: RowSpace,
    pub(super) loaded: BTreeMap<Target, Settled>,
    reached: BTreeSet<Target>,
    pub(super) offers: Vec<super::rehearsal::Offer>,
    /// Times an offered answer's reads were gone through.
    pub(super) examined: u64,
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
            offers: Vec::new(),
            examined: 0,
        };
        let refs: Vec<_> = changes.iter().collect();
        backing.seed(schema, rows, &refs)?;
        Box::new(backing).hydrate(schema)
    }
}

impl Backing {
    pub(super) fn seed(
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
        extend_cone_with_store(
            &self.head.edges,
            &seeds,
            &mut self.reached,
            None,
            |target| output(schema, prior_rows, *target).map(Some),
        )?;
        self.bind_prefixes(schema, next)?;
        self.load(self.reached.iter().copied().collect())
    }

    /// A woken ranked reader may scan a prefix it never read before.
    fn bind_prefixes(&mut self, schema: &Schema, rows: &RowSpace) -> Result<(), Error> {
        if self.head.tree.len() > SMALL_RANK_PARTITION {
            return Ok(());
        }
        let mut subjects = BTreeSet::new();
        for target in &self.reached {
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

    pub(super) fn load(&mut self, mut pending: Vec<Target>) -> Result<(), Error> {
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

    pub(super) fn hydrate(self: Box<Self>, schema: &Schema) -> Result<DerivedState, Error> {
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
}
