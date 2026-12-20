//! Shape, uniqueness and exclusivity rules.

use crate::{AspectDecl, AspectMerge, Error, RelationDecl};
use std::collections::{BTreeMap, BTreeSet};
use worth_id::{SchemaAspectId, TableId};

/// One field of one aspect is unique: per disclosure scope by default, or
/// across the whole branch when declared global.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UniqueDecl {
    pub aspect: SchemaAspectId,
    pub field: usize,
    pub global: bool,
}

impl UniqueDecl {
    pub fn new(aspect: SchemaAspectId, field: usize) -> Self {
        Self {
            aspect,
            field,
            global: false,
        }
    }

    pub fn global(mut self) -> Self {
        self.global = true;
        self
    }
}

/// Check row layouts and relation endpoints before validating scoped rules.
pub fn validate_shapes(
    tables: &BTreeSet<TableId>,
    aspects: &BTreeMap<SchemaAspectId, AspectDecl>,
    relations: &BTreeMap<u32, RelationDecl>,
    presence: SchemaAspectId,
) -> Result<(), Error> {
    for decl in aspects.values() {
        if decl.id() == presence {
            return Err(Error::Schema("aspect 0 is reserved for entity presence"));
        }
        if !tables.contains(&decl.table()) {
            return Err(Error::UnknownTable(decl.table()));
        }
        if decl.manual_rule().is_some()
            && (decl.width() != 1 || decl.merge() != AspectMerge::ThreeWay)
        {
            return Err(Error::Schema(
                "a manual field is a single-field aspect merged three-way",
            ));
        }
        let single = matches!(
            decl.merge(),
            AspectMerge::Counter { .. } | AspectMerge::LastWriterWins | AspectMerge::PreferRicher
        );
        if single && decl.width() != 1 {
            return Err(Error::Schema(
                "a counter, last-writer-wins or prefer-richer aspect holds one field",
            ));
        }
    }
    let mut linked = BTreeSet::new();
    for relation in relations.values() {
        if relation.kind() == u32::MAX {
            return Err(Error::Schema(
                "relation kind u32::MAX is reserved for record references",
            ));
        }
        if let Some((field, _)) = relation.linked_field() {
            let decl = aspects.get(&field).ok_or(Error::UnknownAspect(field))?;
            if decl.table() != relation.from()
                || decl.width() != 1
                || !linked.insert(field)
                || relation.max_out() != Some(1)
                || relation.symmetric()
                || relation.owned()
                || relation.identified().is_some()
                || relation.on_delete() == worth_value::DeleteRule::Detach
            {
                return Err(Error::Schema(
                    "a linked field names one directed block or cascade relation",
                ));
            }
        }
        for table in [relation.from(), relation.to()] {
            if !tables.contains(&table) {
                return Err(Error::UnknownTable(table));
            }
        }
        if relation.orbit() {
            return Err(Error::Schema(
                "orbit laws are not enforced yet; drop `orbit` or model the group as an entity",
            ));
        }
        if relation.symmetric() && relation.from() != relation.to() {
            return Err(Error::Schema(
                "a symmetric relation joins one table to itself",
            ));
        }
        if let Some(endpoints) = relation.identified() {
            let decl = aspects
                .get(&endpoints)
                .ok_or(Error::UnknownAspect(endpoints))?;
            if decl.width() != 2 || decl.merge() != AspectMerge::ThreeWay || relation.symmetric() {
                return Err(Error::Schema(
                    "an identified relation is directed, its endpoints one two-field three-way aspect",
                ));
            }
        }
    }
    Ok(())
}

pub fn validate_keys(
    aspects: &BTreeMap<SchemaAspectId, AspectDecl>,
    unique: &[UniqueDecl],
    one_of: &[Vec<SchemaAspectId>],
) -> Result<(), Error> {
    let aspect = |id: &SchemaAspectId| aspects.get(id).ok_or(Error::UnknownAspect(*id));
    for unique in unique {
        if unique.field >= aspect(&unique.aspect)?.width() {
            return Err(Error::Schema("a unique field lies beyond its aspect"));
        }
    }
    for group in one_of {
        let tables: BTreeSet<_> = group
            .iter()
            .map(|id| aspect(id).map(AspectDecl::table))
            .collect::<Result<_, _>>()?;
        if tables.len() != 1 || group.len() < 2 {
            return Err(Error::Schema(
                "an exclusive group names two or more aspects of one table",
            ));
        }
    }
    Ok(())
}
