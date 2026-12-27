//! Infer longest predecessor paths once, before publishing a schema.
use super::{ranks::Phase, Catalog, DerivedDecl, Order, Schema};
use crate::rows::{directory_key, RowKey};
use crate::{Error, RankedFootprint};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};
use worth_id::{SchemaAspectId, TableId};
use worth_value::Value;

type Extract = Arc<dyn Fn(&[Value]) -> Result<RankedFootprint, Error> + Send + Sync>;
#[derive(Clone)]
pub(crate) struct Binding(pub(crate) SchemaAspectId, pub(crate) Extract, u64);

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
        self.footprint = Some(Binding(field, Arc::new(extract), version));
        self
    }

    /// Projection source and deployment version of the rebuildable index.
    pub fn footprint_binding(&self) -> Option<(SchemaAspectId, u64)> {
        self.footprint.as_ref().map(|b| (b.0, b.2))
    }

    /// Infer the earliest layer that sees the declared tables and output
    /// or index aspects. Reading one's own emission means earlier ranks.
    #[must_use]
    pub fn ranked_auto(
        mut self,
        field: SchemaAspectId,
        owner: SchemaAspectId,
        reads: &[TableId],
        inputs: &[SchemaAspectId],
    ) -> Self {
        self = self.ranked(field, owner, 0);
        self.automatic = true;
        self.reads = reads.to_vec();
        self.inputs = inputs.to_vec();
        self
    }
}

impl Schema {
    pub(crate) fn has_footprints(&self) -> bool {
        !self.0.footprints.is_empty()
    }

    pub(crate) fn ranked_stage(&self, output: SchemaAspectId) -> Option<u16> {
        match self.phase(output) {
            Some(Phase::Ranked(stage)) => Some(stage),
            Some(Phase::Terminal(_)) | None => None,
        }
    }

    pub(crate) fn refined(&self) -> bool {
        self.0.refined
    }

    // The first stage cannot itself have a derived binding: the source
    // would have to be a still earlier stage on this very root. An explicit
    // authored extent therefore also describes cross-rank prerequisites.
    pub(crate) fn prerequisite_stage(&self, table: TableId) -> Option<u16> {
        let (stage, binding) = self.footprint_stages(table).next()?;
        binding.map(|_| stage)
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

    pub(crate) fn footprint_stages(
        &self,
        table: TableId,
    ) -> impl Iterator<Item = (u16, Option<&Binding>)> {
        self.0
            .footprints
            .get(&table)
            .into_iter()
            .flatten()
            .map(|(&stage, b)| (stage, b.as_ref()))
    }

    pub(crate) fn footprint(&self, table: TableId, stage: u16) -> Option<&Binding> {
        self.0.footprints.get(&table)?.get(&stage)?.as_ref()
    }

    /// Whether `key` moves ranked scheduling: an entity's placement, a
    /// rank, or an input bound to a footprint.
    pub(crate) fn footprint_relevant(&self, key: &RowKey) -> bool {
        *key == directory_key(key.entity())
            || key.bundled()
                && self.derived_for_table(key.entity().table()).any(|(_, d)| {
                    d.rank_input() == Some(key.aspect())
                        || d.footprint_binding()
                            .is_some_and(|(field, _)| field == key.aspect())
                })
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
                relevant && (every || binding.is_some_and(|b| b.0 == aspect))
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

// A stage has one conservative image per authored root, covering every
// sibling output at that level. Unbound tables remain universal barriers.
fn projections(c: &mut Catalog) -> Result<(), Error> {
    if !c.derived.iter().any(|d| d.footprint.is_some()) {
        return Ok(());
    }
    c.refined = c
        .derived
        .iter()
        .any(|d| d.footprint.is_some() && matches!(d.order, Order::Ranked { .. }));
    let mut defaults = BTreeMap::new();
    for d in &c.derived {
        let mut table = subject(c, d)?;
        let stage = match d.order {
            Order::Index(_) => {
                if let Some(b) = &d.footprint {
                    defaults.insert(table, b);
                }
                continue;
            }
            Order::Ranked { stage, .. } => {
                if c.refined {
                    stage
                } else {
                    0
                }
            }
            Order::Unranked => continue,
        };
        while let Some(writer) = c.emitted.get(&table) {
            table = c
                .aspects
                .get(writer)
                .ok_or(Error::UnknownAspect(*writer))?
                .table();
        }
        if c.rank_parents.contains_key(&table) {
            let rank = c
                .ranks
                .get(&table)
                .ok_or(Error::Schema("missing parent rank"))?;
            table = c
                .aspects
                .get(rank)
                .ok_or(Error::UnknownAspect(*rank))?
                .table();
        }
        let slot = c
            .footprints
            .entry(table)
            .or_default()
            .entry(stage)
            .or_default();
        if let Some(b) = &d.footprint
            && slot.replace(b.clone()).is_some()
        {
            return Err(Error::Schema("one footprint per root table and stage"));
        }
    }
    for (&table, stages) in &mut c.footprints {
        if let Some(&default) = defaults.get(&table) {
            for slot in stages.values_mut() {
                slot.get_or_insert_with(|| default.clone());
            }
        }
    }
    Ok(())
}

fn dependencies(
    c: &Catalog,
    d: &DerivedDecl,
    table: TableId,
) -> Result<BTreeSet<SchemaAspectId>, Error> {
    let mut deps = BTreeSet::new();
    if let Some(binding) = &d.footprint {
        deps.insert(binding.0);
    }
    if let Some(&writer) = c.emitted.get(&table) {
        deps.insert(writer);
    }
    for &t in &d.reads {
        if let Some(&writer) = c.emitted.get(&t)
            && writer != d.output
        {
            deps.insert(writer);
        }
    }
    // A managed index can be fed by a ranked scalar directly or by
    // a fixed projection of several such outputs on the read table.
    for index in &c.indexes {
        let id = index.aspect();
        let Some(a) = c.aspects.get(&id).filter(|a| d.reads.contains(&a.table())) else {
            continue;
        };
        for &source in std::iter::once(&id).chain(a.index_sources()) {
            if source != d.output && matches!(c.phases.get(&source), Some(Phase::Ranked(_))) {
                deps.insert(source);
            }
        }
    }
    for input in &d.inputs {
        let a = c.aspects.get(input).ok_or(Error::UnknownAspect(*input))?;
        if let Some(&writer) = c.emitted.get(&a.table()) {
            deps.insert(writer);
        }
        for source in std::iter::once(input).chain(a.index_sources()) {
            if matches!(c.phases.get(source), Some(Phase::Ranked(_))) {
                deps.insert(*source);
            }
        }
        if a.index_sources().is_empty()
            && !matches!(c.phases.get(input), Some(Phase::Ranked(_)))
            && !c.indexes.iter().any(|index| index.aspect() == *input)
        {
            return Err(Error::Schema("expected a ranked upstream producer"));
        }
    }
    Ok(deps)
}

fn subject(c: &Catalog, d: &DerivedDecl) -> Result<TableId, Error> {
    let table = c
        .aspects
        .get(&d.output)
        .ok_or(Error::UnknownAspect(d.output))?
        .table();
    if let Some(Binding(field, _, _)) = &d.footprint
        && (match d.order {
            Order::Index(_) => c.derived.iter().any(|p| p.output == *field),
            Order::Ranked { .. } => !matches!(c.phases.get(field), Some(Phase::Ranked(_))),
            Order::Unranked => true,
        } || c.emitted.contains_key(&table)
            || c.rank_parents.contains_key(&table)
            || c.aspects.get(field).is_none_or(|a| {
                a.table() != table
                    || a.policies()
                        .iter()
                        .any(|p| *p != worth_authz::FieldPolicy::Open)
            }))
    {
        return Err(Error::Schema(
            "footprint requires an open authored input or an earlier ranked output on this root",
        ));
    }
    Ok(table)
}

pub(super) fn bind(c: &mut Catalog) -> Result<(), Error> {
    let mut pending = BTreeMap::new();
    let mut children = BTreeMap::<_, Vec<_>>::new();
    let mut ready = BTreeSet::new();
    let mut levels = BTreeMap::<_, u16>::new();
    for (i, d) in c.derived.iter().enumerate() {
        let table = subject(c, d)?;
        let Order::Ranked { stage, .. } = d.order else {
            continue;
        };
        let deps = dependencies(c, d, table)?;
        for &writer in &deps {
            if !matches!(c.phases.get(&writer), Some(Phase::Ranked(_))) {
                return Err(Error::Schema("unranked stage input"));
            }
            children.entry(writer).or_default().push(d.output);
        }
        if deps.is_empty() {
            ready.insert(d.output);
        }
        levels.insert(d.output, if d.automatic { 0 } else { stage });
        pending.insert(d.output, (i, deps.len()));
    }
    while let Some(id) = ready.pop_first() {
        let missing = || Error::Schema("missing producer");
        let (i, _) = pending.remove(&id).ok_or_else(missing)?;
        let level = levels.get(&id).copied().ok_or_else(missing)?;
        let d = c.derived.get_mut(i).ok_or_else(missing)?;
        if let Order::Ranked { stage, .. } = &mut d.order {
            if !d.automatic && *stage < level {
                return Err(Error::Schema("fixed stage precedes its writer"));
            }
            *stage = level;
            c.phases.insert(id, Phase::Ranked(level));
        }
        for next in children.remove(&id).unwrap_or_default() {
            let next_level = level
                .checked_add(1)
                .ok_or(Error::Schema("stage overflow"))?;
            let at = levels.entry(next).or_default();
            *at = (*at).max(next_level);
            let (_, count) = pending.get_mut(&next).ok_or(Error::ProducerStageCycle)?;
            *count -= 1;
            if *count == 0 {
                ready.insert(next);
            }
        }
    }
    if !pending.is_empty() {
        return Err(Error::ProducerStageCycle);
    }
    projections(c)
}
