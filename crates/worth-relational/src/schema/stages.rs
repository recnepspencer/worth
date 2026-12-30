//! Infer longest predecessor paths once, before publishing a schema.
mod plan;
use super::{Catalog, DerivedDecl, Order, Schema};
use crate::rows::{directory_key, RowKey};
use crate::{Error, RankedFootprint};
pub(crate) use plan::{GroupSet, Plan};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};
use worth_id::{SchemaAspectId, TableId};
use worth_value::Value;

type Extract = Arc<dyn Fn(&[Value]) -> Result<RankedFootprint, Error> + Send + Sync>;
#[derive(Clone)]
pub(crate) enum Binding {
    Projection(SchemaAspectId, Extract, u64),
    GlobalBarrier(&'static str),
}

impl DerivedDecl {
    /// Bind an authored input on the rank index or a prerequisite output on a ranked producer.
    #[must_use]
    pub fn footprint(
        self,
        field: SchemaAspectId,
        extract: impl Fn(&[Value]) -> Result<RankedFootprint, Error> + Send + Sync + 'static,
    ) -> Self {
        self.footprint_versioned(field, 1, extract)
    }

    /// Change the version when the extractor changes for the same field.
    #[must_use]
    pub fn footprint_versioned(
        mut self,
        field: SchemaAspectId,
        version: u64,
        extract: impl Fn(&[Value]) -> Result<RankedFootprint, Error> + Send + Sync + 'static,
    ) -> Self {
        self.footprint = Some(Binding::Projection(field, Arc::new(extract), version));
        self
    }

    /// Projection source and deployment version of the rebuildable index.
    pub fn footprint_binding(&self) -> Option<(SchemaAspectId, u64)> {
        match &self.footprint {
            Some(Binding::Projection(field, _, version)) => Some((*field, *version)),
            _ => None,
        }
    }

    /// Serialize every rank in this partition. Schema admission checks the reason.
    #[must_use]
    pub fn global_barrier(mut self, reason: &'static str) -> Self {
        self.footprint = Some(Binding::GlobalBarrier(reason));
        self
    }

    pub fn is_global_barrier(&self) -> bool {
        matches!(self.footprint, Some(Binding::GlobalBarrier(_)))
    }
}

impl Schema {
    pub(crate) fn has_footprints(&self) -> bool {
        !self.0.footprints.is_empty()
    }

    pub(crate) fn ranked_stage(&self, output: SchemaAspectId) -> Option<u16> {
        let (_, d) = self.producer(output)?;
        matches!(d.order, Order::Ranked { .. }).then_some(d.level)
    }

    pub(crate) fn refined(&self) -> bool {
        self.0.refined
    }

    // The first stage cannot itself have a derived binding: the source
    // would have to be a still earlier stage on this very root. An explicit
    // authored extent or barrier also describes cross-rank prerequisites.
    pub(crate) fn prerequisite_stage(&self, table: TableId) -> Option<u16> {
        self.footprint_stages(table).next().map(|(stage, _)| stage)
    }

    // A declaration elsewhere in the program cannot add stages to an
    // independent disclosure class. Include clean tables in this test.
    pub(crate) fn cross_stage_owner(&self, table: TableId) -> bool {
        let owner = |t| self.classes().child(t).map(|c| c.owner);
        let class = owner(table);
        let mut levels = self
            .0
            .footprints
            .iter()
            .filter(|(t, _)| owner(**t) == class)
            .flat_map(|(_, stages)| stages.keys());
        levels
            .next()
            .is_some_and(|first| levels.any(|stage| stage != first))
    }

    pub(crate) fn prerequisite_stages(&self) -> impl Iterator<Item = u16> {
        self.0
            .footprints
            .keys()
            .filter_map(|&table| self.prerequisite_stage(table))
    }

    pub(crate) fn footprint_stages(&self, table: TableId) -> impl Iterator<Item = (u16, &Binding)> {
        self.0
            .footprints
            .get(&table)
            .into_iter()
            .flatten()
            .map(|(&stage, b)| (stage, b))
    }

    pub(crate) fn footprint(&self, table: TableId, stage: u16) -> Option<&Binding> {
        self.0.footprints.get(&table)?.get(&stage)
    }

    /// Whether `key` moves ranked scheduling: an entity's placement, a
    /// rank, or an input bound to a footprint.
    pub(crate) fn footprint_relevant(&self, key: &RowKey) -> bool {
        *key == directory_key(key.entity())
            || key.bundled()
                && (self.rank_field(key.entity().table()) == Some(key.aspect()) ||
                self.footprint_stages(key.entity().table()).any(|(_, b)| matches!(b, Binding::Projection(field, _, _) if *field == key.aspect())))
    }

    /// The stages of `key`'s root whose image `key` moves. A placement or
    /// rank moves every stage, a bound input only the stages it binds.
    pub(crate) fn footprint_moves(&self, key: &RowKey) -> impl Iterator<Item = u16> + '_ {
        let (table, aspect) = (key.entity().table(), key.aspect());
        let mut stages = self.footprint_stages(table).peekable();
        let relevant = stages.peek().is_some() && self.footprint_relevant(key);
        let every = !key.bundled() || self.rank_field(table) == Some(aspect);
        stages
            .filter(move |(_, binding)| {
                relevant
                    && (every
                        || matches!(binding, Binding::Projection(field, _, _) if *field == aspect))
            })
            .map(|(stage, _)| stage)
    }

    /// The producer of `output`, with the number its targets carry.
    pub(crate) fn producer(&self, output: SchemaAspectId) -> Option<(u32, &super::DerivedDecl)> {
        let &decl = self.0.derived_by_output.get(&output)?;
        self.derived()
            .get(worth_id::u32_to_usize(decl))
            .map(|d| (decl, d))
    }

    pub(crate) fn derived_for_table(
        &self,
        table: TableId,
    ) -> impl Iterator<Item = (u32, &super::DerivedDecl)> + '_ {
        let derived = self.derived();
        self.0
            .derived_by_table
            .get(&table)
            .into_iter()
            .flatten()
            .filter_map(move |&decl| derived.get(worth_id::u32_to_usize(decl)).map(|d| (decl, d)))
    }
}

/// Pre-builds output -> declaration and table -> declarations maps once during schema build.
pub(super) fn bind_lookup(catalog: &mut Catalog) -> Result<(), Error> {
    for (number, decl) in super::decl_numbers(&catalog.derived) {
        let table = catalog
            .aspects
            .get(&decl.output)
            .ok_or(Error::UnknownAspect(decl.output))?
            .table();
        if decl.occupancy.is_some() {
            catalog.group_writers.push(number);
        }
        if catalog
            .derived_by_output
            .insert(decl.output, number)
            .is_some()
        {
            return Err(Error::Schema("two derived outputs write one aspect"));
        }
        catalog
            .derived_by_table
            .entry(table)
            .or_default()
            .push(number);
    }
    Ok(())
}

// Every producer must qualify independently, before sibling projections
// are combined into the single scheduling image for a root and level.
fn projections(c: &mut Catalog) -> Result<(), Error> {
    let mut defaults = BTreeMap::new();
    for d in &c.derived {
        if let Order::Index(_) = d.order
            && let Some(b) = &d.footprint
        {
            defaults.insert(subject(c, d)?, b);
        }
    }
    // A uniform root extent covers the entire chain in one DAG node.
    // Preserve levels when an override can change the scheduling image.
    c.refined = c.derived.iter().any(|d| {
        let Order::Ranked { field, .. } = d.order else {
            return false;
        };
        match &d.footprint {
            Some(Binding::Projection(..)) => true,
            Some(Binding::GlobalBarrier(_)) => c
                .aspects
                .get(&field)
                .is_some_and(|a| defaults.contains_key(&a.table())),
            None => false,
        }
    });
    let mut overrides = BTreeSet::new();
    for d in &c.derived {
        let Order::Ranked { field, .. } = d.order else {
            continue;
        };
        let root = c
            .aspects
            .get(&field)
            .ok_or(Error::UnknownAspect(field))?
            .table();
        if d.fixed.is_some() {
            continue;
        }
        let stage = if c.refined { d.level } else { 0 };
        let stages = c.footprints.entry(root).or_default();
        if let Some(binding) = &d.footprint {
            if !overrides.insert((root, stage)) {
                match stages.get(&stage) {
                    Some(Binding::Projection(source, _, version))
                        if d.footprint_binding() == Some((*source, *version)) =>
                    {
                        continue
                    }
                    Some(Binding::GlobalBarrier(_)) if d.is_global_barrier() => continue,
                    _ => return Err(Error::Schema("one footprint per root table and stage")),
                }
            }
            stages.insert(stage, binding.clone());
        } else {
            let default = defaults.get(&root).ok_or(Error::MissingRankedFootprint {
                output: d.output,
                root,
            })?;
            stages.entry(stage).or_insert_with(|| (*default).clone());
        }
    }
    Ok(())
}

fn subject(c: &Catalog, d: &DerivedDecl) -> Result<TableId, Error> {
    let table = c
        .aspects
        .get(&d.output)
        .ok_or(Error::UnknownAspect(d.output))?
        .table();
    if let Some(Binding::GlobalBarrier(reason)) = &d.footprint
        && (!matches!(d.order, Order::Ranked { .. }) || reason.trim().is_empty())
    {
        return Err(Error::Schema(
            "global footprint requires rank and a non-empty reason",
        ));
    }
    if let Some((source, _)) = d.footprint_binding() {
        let root = match d.order {
            Order::Index(_)
                if !c.derived.iter().any(|p| p.output == source)
                    && !c.emitted.contains_key(&table)
                    && !c.rank_parents.contains_key(&table) =>
            {
                Some(table)
            }
            Order::Ranked { field, .. }
                if c.derived
                    .iter()
                    .any(|p| p.output == source && matches!(p.order, Order::Ranked { .. })) =>
            {
                c.aspects.get(&field).map(|a| a.table())
            }
            Order::Index(_) | Order::Ranked { .. } | Order::Unranked => None,
        };
        if c.aspects.get(&source).is_none_or(|a| {
            Some(a.table()) != root
                || a.policies()
                    .iter()
                    .any(|p| *p != worth_authz::FieldPolicy::Open)
        }) {
            return Err(Error::Schema("footprint requires an open authored input or an earlier ranked output on this root"));
        }
    }
    Ok(table)
}

pub(super) fn bind(c: &mut Catalog) -> Result<(), Error> {
    for d in &c.derived {
        subject(c, d)?;
    }
    c.plan = Plan::bind(c)?;
    projections(c)
}
