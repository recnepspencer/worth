//! A measured projection is a reserved output, never an application callback.
use super::{
    AspectDecl, AspectMerge, Catalog, DerivedDecl, DerivedOutput, IndexDecl, Schema, Unproduced,
};
use crate::Error;
use std::collections::BTreeMap;
use worth_authz::FieldPolicy;
use worth_id::{usize_to_u64, Derivation, SchemaAspectId, TableId};
use worth_value::Value;

pub(super) fn install(catalog: &mut Catalog) -> Result<(), Error> {
    let mut units = BTreeMap::new();
    for index in &catalog.indexes {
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
        output.measured = true;
        catalog.aspects.insert(aspect, output);
        catalog
            .derived
            .push(DerivedDecl::tracked(aspect, move |reads, row| {
                if !reads.exists(row)? {
                    return Ok(DerivedOutput::Absent);
                }
                let [a, b, c] = sources.map(|key| reads.get(row, key));
                contribution(owner, [a?.as_deref(), b?.as_deref(), c?.as_deref()])
            }));
    }
    Ok(())
}

fn contribution(
    owner: TableId,
    fields: [Option<&[Value]>; 3],
) -> Result<DerivedOutput, Unproduced> {
    match fields {
        [Some([a @ Value::Entity(id)]), Some([b @ Value::Int(_)]), Some([c @ Value::Int(_)])]
            if id.table() == owner =>
        {
            Ok(DerivedOutput::Inline(vec![a.clone(), b.clone(), c.clone()]))
        }
        _ => Err(Unproduced::refused("missing or invalid group contribution")),
    }
}

impl Schema {
    pub(crate) fn measured(&self, aspect: SchemaAspectId) -> bool {
        self.0.aspects.get(&aspect).is_some_and(|a| a.measured)
    }

    pub(crate) fn authored(&self, aspect: SchemaAspectId) -> Result<(), Error> {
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
