//! A measured projection is a reserved output, never an application callback.
use super::ReductionPlan;
use super::{Catalog, DerivedDecl, DerivedOutput, IndexDecl, Schema, SchemaBuilder};
use crate::schema::ProducerDefect;
use crate::Error;
use std::sync::Arc;
use worth_authz::{Disclosure, FieldAccess, RowRef};
use worth_id::{usize_to_u64, Derivation, SchemaAspectId, TableId};
use worth_value::Value;

impl SchemaBuilder {
    #[must_use]
    pub fn reduction(mut self, plan: ReductionPlan) -> Self {
        self.0.indexes.push(IndexDecl::Reduction {
            aspect: plan.aspect,
            unit: plan.unit,
        });
        self.0.reductions.insert(plan.aspect, plan);
        self
    }
}

impl Schema {
    pub(crate) fn reduction(&self, aspect: SchemaAspectId) -> Result<&ReductionPlan, Error> {
        self.0
            .reductions
            .get(&aspect)
            .ok_or(Error::Schema("missing reduction binding"))
    }

    /// Check static source policies on the class owner or independent member.
    pub(crate) fn observes_sources<'a>(
        &self,
        rights: &Disclosure<'_>,
        owner: RowRef,
        sources: impl IntoIterator<Item = &'a SchemaAspectId>,
    ) -> Result<bool, Error> {
        for &source in sources {
            let access = rights.row(owner, &self.aspect(source)?.shape())?;
            if access.field_access(0) != FieldAccess::Observed {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

pub(super) fn install(catalog: &mut Catalog) -> Result<(), Error> {
    for (slot, decl) in catalog.indexes.iter().enumerate() {
        let IndexDecl::Reduction { aspect, unit } = *decl else {
            continue;
        };
        let plan = catalog
            .reductions
            .get(&aspect)
            .ok_or(Error::Schema("missing reduction binding"))?;
        let sources = plan.sources.clone();
        // Class summaries check only the class owner. That cannot establish
        // authority over an independently linked supplier for each member.
        if plan.reference_owner.is_none()
            && sources
                .iter()
                .any(|source| catalog.pick_links.contains_key(source))
        {
            return Err(Error::Schema(
                "a class reduction cannot read a linked pick or its standing",
            ));
        }
        if unit.is_empty()
            || plan.keys == 0
            || sources.len() <= plan.prefix()
            || catalog
                .derived
                .iter()
                .any(|d| d.output() == aspect || sources.contains(&d.output()))
        {
            return Err(Error::Schema("invalid reduction sources"));
        }
        let owner = worth_schema::install_group(
            slot,
            aspect,
            &sources,
            plan.prefix(),
            Arc::make_mut(&mut catalog.aspects),
            (Arc::make_mut(&mut catalog.classes), plan.reference_owner),
        )?;
        catalog
            .derived
            .push(DerivedDecl::tracked(aspect, move |reads, row| {
                if !reads.exists(row)? {
                    return Ok(DerivedOutput::Absent);
                }
                let mut values = Vec::with_capacity(sources.len());
                for &source in &sources {
                    let cell = reads.get(row, source)?;
                    let Some([v]) = cell.as_deref() else {
                        return Err(reads.defect(ProducerDefect::MissingRow).into());
                    };
                    values.push(v.clone());
                }
                if !matches!(values.first(),Some(Value::Entity(id)) if id.table()==owner) {
                    return Err(reads.defect(ProducerDefect::OutsideClass).into());
                }
                Ok(DerivedOutput::Inline(values))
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
        let sources = catalog
            .reductions
            .get(&aspect)
            .ok_or(Error::Schema("expected a signed reduction"))?
            .signed_sources()?;
        if output
            .policies()
            .iter()
            .any(|p| *p != worth_authz::FieldPolicy::Open)
        {
            return Err(Error::Schema("floor requires open inputs"));
        }
        if rule.table != output.table()
            || rule.owner.is_some()
            || !rule.follows.is_empty()
            || !floors.insert(sources)
        {
            return Err(Error::Schema(
                "expected one floor per measured input on its own table",
            ));
        }
        rule.reads.extend(sources);
    }
    Ok(())
}

impl Schema {
    pub fn protects_group(&self, table: TableId) -> bool {
        self.invariants().iter().any(|rule| {
            rule.table == table && matches!(rule.input, super::InvariantInput::Nonnegative(_))
        })
    }

    pub fn has_floors(&self) -> bool {
        self.invariants()
            .iter()
            .any(|rule| matches!(rule.input, super::InvariantInput::Nonnegative(_)))
    }

    pub(crate) fn has_reductions(&self) -> bool {
        !self.0.reductions.is_empty()
    }

    pub(crate) fn measured(&self, aspect: SchemaAspectId) -> bool {
        self.0
            .aspects
            .get(&aspect)
            .is_some_and(|a| a.group_slot().is_some())
    }

    pub(crate) fn group_slot(&self, aspect: SchemaAspectId) -> Result<usize, Error> {
        self.aspect(aspect)?
            .group_slot()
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
    pub fn index_binding(
        &self,
        hash: Derivation,
        aspect: SchemaAspectId,
    ) -> Result<Derivation, Error> {
        let source = self.aspect(aspect)?;
        let mut hash = hash
            .fixed(&source.table().get().to_le_bytes())
            .fixed(&aspect.get().to_le_bytes())
            .u64(usize_to_u64(source.index_sources().len()));
        if let Some(owner) = self.index_owner(aspect) {
            hash = hash.framed(b"owner").fixed(&owner.get().to_le_bytes());
        }
        for input in source.index_sources() {
            hash = hash.fixed(&input.get().to_le_bytes());
        }
        Ok(hash)
    }

    pub fn group_binding(
        &self,
        hash: Derivation,
        position: usize,
        aspect: SchemaAspectId,
        unit: &str,
    ) -> Result<Derivation, Error> {
        let (owner, via) = if let Some(owner) = self.reduction(aspect)?.reference_owner {
            (owner, None)
        } else {
            let class = self
                .classes()
                .child(self.aspect(aspect)?.table())
                .ok_or(Error::Schema("group class"))?;
            (class.owner, Some(class.via))
        };
        Ok(hash
            .fixed(&[if via.is_some() { 7 } else { 8 }])
            .u64(usize_to_u64(position))
            .fixed(&owner.get().to_le_bytes())
            .fixed(&via.unwrap_or_default().to_le_bytes())
            .framed(unit.as_bytes())
            .u64(self.reduction(aspect)?.fingerprint)
            .u64(usize_to_u64(self.reduction(aspect)?.keys))
            .u64(usize_to_u64(self.reduction(aspect)?.order)))
    }
}
