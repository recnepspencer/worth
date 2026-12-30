//! Demand-driven hydration backed by one paged [`BranchDerived`].
//! Forward cones are walked exclusively through `worth-signal`'s
//! [`extend_cone_with_store`] over [`PagedEdgeStore`].
use std::collections::{BTreeMap, BTreeSet};

use worth_id::usize_to_u64;
use worth_signal::{extend_cone_with_store, EdgeSeed, EdgeStore};

use super::advance::{declare_for, is_directory, output, replacements};
use super::heads::BranchDerived;
use super::persist::{load_reads, DerivedParts, Settled};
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
    /// The targets in the forward cone, each with all it read.
    pub(super) loaded: BTreeMap<Target, Settled>,
    /// Targets only read, each with its output alone. Nothing changes one
    /// until a cone reaches it, and the walk over the head's edges finds it
    /// before the commit that could mark it.
    pub(super) outputs: BTreeMap<Target, Settled>,
    /// What the working graph has not started yet, or not with its reads.
    pub(super) fresh: BTreeMap<Target, Settled>,
    /// Targets whose reads could be loaded, or were found `damaged`, with
    /// everything they stand on.
    checked: BTreeSet<Target>,
    /// A page behind a checked target could not be loaded. The graph then
    /// holds all of them with their reads, to defer whatever stands on it.
    pub(super) damaged: bool,
    reached: BTreeSet<Target>,
    seed_visits: u64,
    pub(super) offers: Vec<super::rehearsal::Offer>,
    /// Times an offered answer's reads were gone through.
    pub(super) examined: u64,
}

impl BranchDerived {
    /// Opens a working settlement graph containing only the forward cone of
    /// `changes` and the writers a landing reschedules, walked via `worth-signal::extend_cone_with_store`.
    pub(super) fn open_for_changes(
        &self,
        schema: &Schema,
        rows: (&RowSpace, &RowSpace),
        changes: &[RowChange],
        writers: &[Target],
    ) -> Result<DerivedState, Error> {
        let mut backing = Backing {
            head: self.clone(),
            rows: rows.0.clone(),
            loaded: BTreeMap::new(),
            outputs: BTreeMap::new(),
            fresh: BTreeMap::new(),
            checked: BTreeSet::new(),
            damaged: false,
            reached: BTreeSet::new(),
            seed_visits: 0,
            offers: Vec::new(),
            examined: 0,
        };
        let refs: Vec<_> = changes.iter().collect();
        backing.seed(schema, rows, &refs, writers)?;
        Box::new(backing).hydrate(schema)
    }
}

impl Backing {
    pub(super) fn seed(
        &mut self,
        schema: &Schema,
        rows: (&RowSpace, &RowSpace),
        changes: &[&RowChange],
        writers: &[Target],
    ) -> Result<(), Error> {
        let next = rows.1;
        let mut seeds: Vec<EdgeSeed<RowKey, Target, RowRegions>> = Vec::new();
        // Subjects absent from the head are declared by their creation.
        for &writer in writers {
            if self.head.tree.get(&writer)?.is_some() {
                seeds.push(EdgeSeed::Reader(writer));
            }
        }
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
                declare_for(schema, key.entity(), &mut targets);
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
        self.bind_cuts(schema, next, declared.iter().copied())?;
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
        let entered = extend_cone_with_store(
            &self.head.edges,
            &seeds,
            &mut self.reached,
            None,
            |target| output(schema, prior_rows, *target).map(Some),
        )?;
        self.bind_cuts(
            schema,
            next,
            entered.readers.iter().map(|(_, target)| *target),
        )?;
        self.bind_prefixes(schema, next, &entered.readers)?;
        self.seed_visits += usize_to_u64(entered.readers.len());
        for (_, target) in entered.readers {
            self.load(target)?;
        }
        self.check(schema)
    }

    /// An explicit read of the earlier rank field enumerates a closed prefix.
    /// Bind only its postings, once per partition up to the largest cut.
    /// The candidates themselves are still supplied by the normal row cone.
    fn bind_cuts(
        &mut self,
        schema: &Schema,
        rows: &RowSpace,
        readers: impl Iterator<Item = Target>,
    ) -> Result<(), Error> {
        if self.head.tree.len() <= SMALL_RANK_PARTITION {
            return Ok(());
        }
        let mut cuts = BTreeMap::new();
        for target in readers {
            let d = schema.numbered(target.0)?;
            let Order::Ranked { field, .. } = d.order else {
                continue;
            };
            if !d
                .observations()
                .any(|input| input == (crate::Observed::Aspect(field), crate::Reach::EarlierRanks))
                || rows.get(&directory_key(target.1))?.is_none()
            {
                continue;
            }
            let mut targets = Vec::new();
            declare_for(schema, target.1, &mut targets);
            for index in targets {
                if schema.numbered(index.0)?.rank_input() != Some(field) {
                    continue;
                }
                let key = output(schema, rows, index)?;
                if let Some(last) = key.entity().slot().checked_sub(1) {
                    let at = cuts
                        .entry((key.cluster(), target.1.table(), field))
                        .or_insert(last);
                    *at = (*at).max(last);
                }
            }
        }
        let mut postings = BTreeSet::new();
        for ((cluster, table, field), rank) in cuts {
            let at = |r| RowKey::rank_key(cluster, table, field, r);
            self.head
                .edges
                .demanded(at(0), *at(rank).items_range().end(), None, &mut postings)?;
        }
        postings.into_iter().try_for_each(|t| self.hold(t))
    }

    /// A woken ranked reader may scan a prefix it never read before.
    fn bind_prefixes(
        &mut self,
        schema: &Schema,
        rows: &RowSpace,
        readers: &[(usize, Target)],
    ) -> Result<(), Error> {
        if self.head.tree.len() > SMALL_RANK_PARTITION {
            return Ok(());
        }
        let mut subjects = BTreeSet::new();
        for (_, target) in readers {
            if matches!(schema.numbered(target.0)?.order, Order::Ranked { .. })
                && rows.get(&directory_key(target.1))?.is_some()
            {
                subjects.insert(target.1);
            }
        }
        for subject in subjects {
            let mut targets = Vec::new();
            declare_for(schema, subject, &mut targets);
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
            declare_for(schema, subject, &mut inputs);
        }
        inputs.into_iter().try_for_each(|input| self.hold(input))
    }

    /// Loads a target a cone entered with its reads, and the outputs of
    /// what it read.
    fn load(&mut self, target: Target) -> Result<(), Error> {
        if self.loaded.contains_key(&target) {
            return Ok(());
        }
        let settled = self.settled(target)?;
        for input in settled.inputs() {
            self.hold(input)?;
        }
        self.outputs.remove(&target);
        self.fresh.insert(target, settled.clone());
        self.loaded.insert(target, settled);
        Ok(())
    }

    /// Loads the output of a target something reads.
    pub(super) fn hold(&mut self, target: Target) -> Result<(), Error> {
        if !self.holds(&target) {
            let output = self.settled(target)?.output_only();
            self.fresh.insert(target, output.clone());
            self.outputs.insert(target, output);
        }
        Ok(())
    }

    /// Loads every page behind what is `fresh`, through all it stands on:
    /// an output whose inputs can no longer be read is not built upon. The
    /// graph starts none of that history while it can all be read.
    pub(super) fn check(&mut self, schema: &Schema) -> Result<(), Error> {
        let mut pending: Vec<_> = self.fresh.keys().copied().collect();
        while let Some(target) = pending.pop() {
            if self.checked.insert(target) {
                let settled = self.settled(target)?;
                self.damaged = self.damaged || !readable(schema, &self.rows, target, &settled)?;
                pending.extend(settled.inputs());
            }
        }
        if self.damaged {
            for target in self.checked.clone() {
                self.load(target)?;
            }
        }
        Ok(())
    }

    pub(super) fn holds(&self, target: &Target) -> bool {
        self.loaded.contains_key(target) || self.outputs.contains_key(target)
    }

    fn settled(&self, target: Target) -> Result<Settled, Error> {
        let part = self.head.tree.get(&target)?;
        part.ok_or(Error::Corrupt("missing derived target"))?.load()
    }

    pub(super) fn hydrate(mut self: Box<Self>, schema: &Schema) -> Result<DerivedState, Error> {
        self.fresh.clear();
        let held = self.loaded.iter().chain(&self.outputs);
        let mut nodes: Vec<_> = held.map(|(t, s)| (*t, Some(s.clone()))).collect();
        nodes.sort_unstable_by_key(|(t, _)| *t);
        let parts = DerivedParts {
            revision: self.head.revision,
            nodes,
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
            return usize_to_u64(backing.loaded.len() + backing.outputs.len());
        }
        // A witnessed output loads inputs its writer may not see: count only
        // targets reachable from the writer's own outputs.
        let mut pending: Vec<_> = backing.reached.iter().copied().collect();
        let mut own = BTreeSet::new();
        while let Some(target) = pending.pop() {
            if !self.witnesses(target) && backing.holds(&target) && own.insert(target) {
                let read = backing.loaded.get(&target).into_iter();
                pending.extend(read.flat_map(|settled| settled.inputs()));
            }
        }
        usize_to_u64(own.len())
    }
}

/// Whether every page that admitting `target` reads can be loaded.
fn readable(
    schema: &Schema,
    rows: &RowSpace,
    target: Target,
    settled: &Settled,
) -> Result<bool, Error> {
    match output(schema, rows, target).and_then(|_| load_reads(rows, settled)) {
        Ok(()) => Ok(true),
        Err(Error::Store(_)) => Ok(false),
        Err(error) => Err(error),
    }
}
