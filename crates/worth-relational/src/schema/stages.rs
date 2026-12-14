//! Infer longest predecessor paths once, before publishing a schema.
use super::{ranks::Phase, Catalog, DerivedDecl, Order, Schema};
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
    /// Bind the cheap authored input of this root's rank index.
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

    /// Authored source and deployment version of the rebuildable index.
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
        self.derived().iter().any(|d| d.footprint.is_some())
    }
    pub(crate) fn footprint(&self, table: TableId) -> Option<&Binding> {
        self.derived().iter().find_map(|d| {
            let binding = d.footprint.as_ref()?;
            (self.aspect(binding.0).ok()?.table() == table).then_some(binding)
        })
    }
}

fn dependencies(
    c: &Catalog,
    d: &DerivedDecl,
    table: TableId,
) -> Result<BTreeSet<SchemaAspectId>, Error> {
    let mut deps = BTreeSet::new();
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
        && (d.rank_input().is_none()
            || c.emitted.contains_key(&table)
            || c.aspects.get(field).is_none_or(|a| {
                a.table() != table
                    || a.policies()
                        .iter()
                        .any(|p| *p != worth_authz::FieldPolicy::Open)
            })
            || c.derived.iter().any(|p| p.output == *field))
    {
        return Err(Error::Schema(
            "footprint requires a stored input of an authored rank index",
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
        let (i, _) = pending
            .remove(&id)
            .ok_or(Error::Schema("missing producer"))?;
        let level = levels
            .get(&id)
            .copied()
            .ok_or(Error::Schema("missing layer"))?;
        let d = c
            .derived
            .get_mut(i)
            .ok_or(Error::Schema("missing producer"))?;
        if let Order::Ranked { stage, .. } = &mut d.order {
            if !d.automatic && *stage < level {
                return Err(Error::Schema("fixed stage precedes its writer"));
            }
            *stage = level;
            c.phases.insert(id, Phase::Ranked(level));
        }
        for next in children.remove(&id).unwrap_or_default() {
            let at = levels.entry(next).or_default();
            *at = (*at).max(
                level
                    .checked_add(1)
                    .ok_or(Error::Schema("stage overflow"))?,
            );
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
    Ok(())
}
