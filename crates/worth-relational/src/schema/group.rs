//! A measured projection is a reserved output, never an application callback.
use super::{
    AspectDecl, AspectMerge, Catalog, DerivedDecl, DerivedOutput, IndexDecl, Schema, Unproduced,
};
use crate::Error;
use std::collections::BTreeMap;
use worth_authz::FieldPolicy;
use worth_id::{usize_to_u64, Derivation, EntityId, SchemaAspectId, TableId};
use worth_value::Value;

pub(super) fn install(catalog: &mut Catalog) -> Result<(), Error> {
    let mut units = BTreeMap::new();
    for (slot, index) in catalog.indexes.iter().enumerate() {
        let IndexDecl::GroupSum {
            aspect,
            sources,
            unit,
        } = *index
        else {
            continue;
        };
        let [reference, bucket, amount] = sources;
        if reference == bucket
            || reference == amount
            || bucket == amount
            || unit.is_empty()
            || units
                .insert(amount, unit)
                .is_some_and(|other| other != unit)
        {
            return Err(Error::Schema(
                "distinct group sources and a fixed unit required",
            ));
        }
        let table = catalog
            .aspects
            .get(&reference)
            .ok_or(Error::UnknownAspect(reference))?
            .table();
        let owner =
            std::sync::Arc::make_mut(&mut catalog.classes).bind_reference(table, reference)?;
        for input in sources {
            let field = catalog
                .aspects
                .get(&input)
                .ok_or(Error::UnknownAspect(input))?;
            if field.table() != table
                || field.policies() != [FieldPolicy::Open]
                || matches!(
                    field.merge(),
                    AspectMerge::AdditiveSet | AspectMerge::Counter { .. }
                )
                || !field.index_sources.is_empty()
                || catalog.derived.iter().any(|d| d.output() == input)
            {
                return Err(Error::Schema(
                    "group sources are authored open scalar fields of one child",
                ));
            }
        }
        if catalog.aspects.contains_key(&aspect)
            || catalog.derived.iter().any(|d| d.output() == aspect)
            || catalog
                .indexes
                .iter()
                .filter(|i| i.aspect() == aspect)
                .count()
                != 1
        {
            return Err(Error::Schema("group output is reserved"));
        }
        let mut output = AspectDecl::fields(aspect, table, &[FieldPolicy::Open; 3])
            .projected_from(Box::new(sources), None);
        output.group_slot = Some(slot);
        catalog.aspects.insert(aspect, output);
        catalog
            .derived
            .push(DerivedDecl::tracked(aspect, move |reads, row| {
                if !reads.exists(row)? {
                    return Ok(DerivedOutput::Absent);
                }
                let [a, b, c] = sources.map(|key| reads.get(row, key));
                contribution(owner, [a?.as_deref(), b?.as_deref(), c?.as_deref()])
                    .map(|(id, key, value)| {
                        DerivedOutput::Inline(vec![
                            Value::Entity(id),
                            Value::Int(key),
                            Value::Int(value),
                        ])
                    })
                    .map_err(Unproduced::refused)
            }));
    }
    Ok(())
}

/// Bind causal dependencies to authored sources only. The projection is
/// private and the physical slot is assigned by installation.
pub(super) fn bind_floors(catalog: &mut Catalog) -> Result<(), Error> {
    let mut names = std::collections::BTreeSet::new();
    let mut floors = std::collections::BTreeSet::new();
    for rule in &mut catalog.invariants {
        if rule.name.is_empty() || !names.insert(rule.name) {
            return Err(Error::Schema("expected a distinct invariant name"));
        }
        let super::InvariantInput::Nonnegative(aspect) = rule.input else {
            continue;
        };
        let output = catalog
            .aspects
            .get(&aspect)
            .ok_or(Error::UnknownAspect(aspect))?;
        let Some(IndexDecl::GroupSum { sources, .. }) =
            output.group_slot.and_then(|slot| catalog.indexes.get(slot))
        else {
            return Err(Error::Schema("expected a measured floor input"));
        };
        if rule.table != output.table()
            || rule.owner.is_some()
            || !rule.follows.is_empty()
            || !floors.insert(*sources)
        {
            return Err(Error::Schema(
                "expected one floor per measured input on its own table",
            ));
        }
        rule.reads.extend(sources);
    }
    Ok(())
}

pub(crate) fn contribution(
    owner: TableId,
    fields: [Option<&[Value]>; 3],
) -> Result<(EntityId, i64, i64), &'static str> {
    match fields {
        [Some([Value::Entity(id)]), Some([Value::Int(bucket)]), Some([Value::Int(amount)])]
            if id.table() == owner =>
        {
            Ok((*id, *bucket, *amount))
        }
        _ => Err("missing or invalid group contribution"),
    }
}

impl Schema {
    pub(crate) fn protects_group(&self, table: TableId) -> bool {
        self.invariants().iter().any(|rule| {
            rule.table == table && matches!(rule.input, super::InvariantInput::Nonnegative(_))
        })
    }

    pub(crate) fn has_floors(&self) -> bool {
        self.invariants()
            .iter()
            .any(|rule| matches!(rule.input, super::InvariantInput::Nonnegative(_)))
    }

    pub(crate) fn measured(&self, aspect: SchemaAspectId) -> bool {
        self.0
            .aspects
            .get(&aspect)
            .is_some_and(|a| a.group_slot.is_some())
    }

    pub(crate) fn group_slot(&self, aspect: SchemaAspectId) -> Result<usize, Error> {
        self.aspect(aspect)?
            .group_slot
            .ok_or(Error::Schema("expected group index"))
    }

    pub(crate) fn authored(&self, aspect: SchemaAspectId) -> Result<(), Error> {
        self.require_authored(self.aspect(aspect)?.table())?;
        if self.measured(aspect) {
            return Err(Error::Schema("group output is reserved"));
        }
        Ok(())
    }

    /// Common framing for the ordered deployment identity and a cold slot.
    pub(crate) fn index_binding(
        &self,
        hash: Derivation,
        aspect: SchemaAspectId,
    ) -> Result<Derivation, Error> {
        let source = self.aspect(aspect)?;
        let mut hash = hash
            .fixed(&source.table().get().to_le_bytes())
            .fixed(&aspect.get().to_le_bytes())
            .u64(usize_to_u64(source.index_sources.len()));
        if let Some(owner) = self.index_owner(aspect) {
            hash = hash.framed(b"owner").fixed(&owner.get().to_le_bytes());
        }
        for input in &source.index_sources {
            hash = hash.fixed(&input.get().to_le_bytes());
        }
        Ok(hash)
    }

    pub(crate) fn group_binding(
        &self,
        hash: Derivation,
        position: usize,
        aspect: SchemaAspectId,
        unit: &str,
    ) -> Result<Derivation, Error> {
        let class = self
            .classes()
            .child(self.aspect(aspect)?.table())
            .ok_or(Error::Schema("group class"))?;
        Ok(hash
            .fixed(&[7])
            .u64(usize_to_u64(position))
            .fixed(&class.owner.get().to_le_bytes())
            .fixed(&class.via.to_le_bytes())
            .framed(unit.as_bytes())
            .fixed(&[1]))
    }
}
