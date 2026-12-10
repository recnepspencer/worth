//! One entity lowered to relational aspects. The row aspect keeps every
//! declared field in declaration order, so query filters and orders read
//! the declared field positions directly. Beside it: one side aspect per
//! `Counter` field (merged additively) and per secret field (absent when
//! the field is), one key aspect per composite uniqueness constraint, the
//! owner aspect of an owned row, and the derived aspects that feed text
//! and postings indexes. A field kept in a side aspect holds only a
//! placeholder in the row aspect.

use worth_authz::FieldPolicy;
use worth_id::{Derivation, Domain, EntityId, SchemaAspectId, TableId};

use worth_query_decl::{EntityDecl, FieldDecl, ManualCondition, MergeLaw};
use worth_relational::{
    AspectDecl, ManualField, ManualSides, RelationDecl, SchemaBuilder, UniqueDecl,
};
use worth_value::{encode_column, GraphLaw, InlineBytes, Value};

use super::ids::{aspect_id, empty_slot, holds, name_id};
use crate::Error;

/// A composite uniqueness constraint: the digest of its fields (and, for
/// an owned key, the parent) lives in its own one-field aspect, which the
/// relational unique constraint guards. A key with an empty field is not
/// stored, so absent values never collide.
#[derive(Clone, Debug)]
pub(crate) struct UniqueKey {
    pub(crate) fields: Vec<usize>,
    pub(crate) with_parent: bool,
    pub(crate) aspect: SchemaAspectId,
}

/// An owned row's parent: an owning edge parent → child, and the parent
/// recorded on the child so invariants can name it from the key alone.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Owner {
    pub(crate) relation: u32,
    pub(crate) aspect: SchemaAspectId,
}

/// What a derived index aspect holds.
#[derive(Clone, Debug)]
pub(crate) enum Derived {
    /// The text fields joined, for a text index without an extractor.
    Joined(Vec<usize>),
    /// One field's value as stored, for an extractor to read.
    Field(usize),
    /// A `SpatialBox` field of `axes` axes as six integer grid corners.
    Corners { field: usize, axes: u8 },
}

#[derive(Clone, Debug)]
pub(crate) struct DerivedAspect {
    pub(crate) aspect: SchemaAspectId,
    pub(crate) source: Derived,
}

/// The aspects one entity's rows are stored in.
#[derive(Clone, Debug)]
pub(crate) struct EntityLayout {
    pub(crate) name: &'static str,
    pub(crate) table: TableId,
    pub(crate) fields: &'static [FieldDecl],
    pub(crate) row: SchemaAspectId,
    /// The side aspect of each counter and secret field, by field.
    pub(crate) sides: Vec<(usize, SchemaAspectId)>,
    pub(crate) uniques: Vec<UniqueKey>,
    pub(crate) owner: Option<Owner>,
    pub(crate) derived: Vec<DerivedAspect>,
}

/// The row aspect `aspect` with every manual field of `fields` marked, its
/// condition compiled into the closure the spine evaluates.
fn manual_fields(mut aspect: AspectDecl, fields: &[FieldDecl]) -> Result<AspectDecl, Error> {
    for (index, field) in fields.iter().enumerate() {
        let shape = field.shape();
        if shape.merge() != MergeLaw::Manual {
            continue;
        }
        let at = u32::try_from(index)
            .map_err(|_| Error::unsupported(field.name(), "a field past 2^32"))?;
        let mut manual = ManualField::new(at);
        if let Some(source) = shape.manual_condition() {
            let condition = ManualCondition::admit(field.name(), shape.kind(), source)?;
            manual = manual.when(move |sides: ManualSides<'_>| {
                condition.escalates([sides.base, sides.ours, sides.theirs])
            });
        }
        if let Some(ability) = shape.resolution_ability() {
            manual = manual.resolved_by(ability);
        }
        aspect = aspect.manual(manual);
    }
    Ok(aspect)
}

/// One aspect write: `Some` puts the fields, `None` removes the aspect.
type AspectWrite = (SchemaAspectId, Option<Vec<Value>>);

impl EntityLayout {
    pub(super) fn lower(decl: &EntityDecl) -> Result<(Self, Vec<AspectDecl>), Error> {
        let (name, table, fields) = (decl.name(), decl.table(), decl.field_decls());
        let row = aspect_id(name, "row", 0);
        let policies: Vec<FieldPolicy> = (fields.iter())
            .map(|f| match f.shape().policy() {
                FieldPolicy::Secret => FieldPolicy::Open,
                policy @ (FieldPolicy::Open
                | FieldPolicy::Sensitive
                | FieldPolicy::Capability(_)) => policy,
            })
            .collect();
        let mut aspects = vec![manual_fields(
            AspectDecl::fields(row, table, &policies),
            fields,
        )?];
        let mut sides = Vec::new();
        for (index, field) in fields.iter().enumerate() {
            if field.shape().policy() == FieldPolicy::Secret {
                let aspect = aspect_id(name, "secret", index);
                aspects.push(AspectDecl::fields(aspect, table, &[FieldPolicy::Secret]));
                sides.push((index, aspect));
                continue;
            }
            if field.shape().merge() != MergeLaw::DeltaSum {
                continue;
            }
            // Assembly admits only an open Int counter.
            let aspect = aspect_id(name, "counter", index);
            aspects.push(AspectDecl::counter(aspect, table, i64::MIN, i64::MAX));
            sides.push((index, aspect));
        }
        let mut uniques = Vec::new();
        for (index, unique) in decl.unique_decls().iter().enumerate() {
            let keys: Vec<usize> = unique.fields().collect();
            let aspect = aspect_id(name, "unique", index);
            let policy = key_policy(name, fields, &keys)?;
            aspects.push(AspectDecl::fields(aspect, table, &[policy]));
            uniques.push((
                UniqueKey {
                    fields: keys,
                    with_parent: false,
                    aspect,
                },
                unique.is_global(),
            ));
        }
        let owner = match decl.owner() {
            None => None,
            Some(owner) => {
                let aspect = aspect_id(name, "owner", 0);
                aspects.push(AspectDecl::fields(aspect, table, &[FieldPolicy::Open]));
                if let Some(key) = owner.key() {
                    let unique = aspect_id(name, "owned-key", key);
                    aspects.push(AspectDecl::fields(
                        unique,
                        table,
                        &[key_policy(name, fields, &[key])?],
                    ));
                    let key = UniqueKey {
                        fields: vec![key],
                        with_parent: true,
                        aspect: unique,
                    };
                    uniques.push((key, false));
                }
                Some(Owner {
                    relation: name_id("owned", name),
                    aspect,
                })
            }
        };
        let layout = Self {
            name,
            table,
            fields,
            row,
            sides,
            uniques: uniques.iter().map(|(key, _)| key.clone()).collect(),
            owner,
            derived: Vec::new(),
        };
        Ok((layout, aspects))
    }

    /// Declares the layout's uniqueness and ownership on `builder`.
    pub(super) fn constrain(
        &self,
        decl: &EntityDecl,
        mut builder: SchemaBuilder,
        parent: Option<TableId>,
    ) -> SchemaBuilder {
        let globals = decl.unique_decls().iter().map(|u| u.is_global());
        for (key, global) in self
            .uniques
            .iter()
            .zip(globals.chain(std::iter::repeat(false)))
        {
            let unique = UniqueDecl::new(key.aspect, 0);
            builder = builder.unique(if global { unique.global() } else { unique });
        }
        if let (Some(owner), Some(parent)) = (self.owner, parent) {
            let relation = RelationDecl::new(owner.relation, parent, self.table).laws(&[
                GraphLaw::NoSelfEdge,
                GraphLaw::Owned,
                GraphLaw::Cardinality {
                    max_out: None,
                    max_in: Some(1),
                },
            ]);
            builder = builder.relation(relation);
        }
        builder
    }

    /// The side aspect a counter or secret field is kept in.
    pub(crate) fn side_of(&self, field: usize) -> Option<SchemaAspectId> {
        self.sides
            .iter()
            .find(|(f, _)| *f == field)
            .map(|(_, aspect)| *aspect)
    }

    /// The aspect writes storing `slots` (one per declared field) on a row
    /// whose owner, when it is owned, is `parent`.
    pub(crate) fn writes(
        &self,
        slots: &[Option<Value>],
        parent: Option<EntityId>,
    ) -> Result<Vec<AspectWrite>, Error> {
        if slots.len() != self.fields.len() {
            return Err(Error::unsupported(
                self.name,
                "a row has one slot per declared field",
            ));
        }
        let row = (self.fields.iter().zip(slots).enumerate())
            .map(|(index, (field, slot))| match (slot, self.side_of(index)) {
                (Some(value), None) => value.clone(),
                _ => empty_slot(field.shape().kind()),
            })
            .collect();
        let mut writes = vec![(self.row, Some(row))];
        for (field, aspect) in &self.sides {
            // `slots` holds one slot per declared field (checked above), and
            // every side aspect's field is declared.
            let slot = slots.get(*field).cloned().flatten();
            writes.push((*aspect, slot.map(|value| vec![value])));
        }
        for key in &self.uniques {
            writes.push((
                key.aspect,
                unique_digest(key, slots, parent)?.map(|d| vec![d]),
            ));
        }
        if let (Some(owner), Some(parent)) = (self.owner, parent) {
            writes.push((owner.aspect, Some(vec![Value::Entity(parent)])));
        }
        for derived in &self.derived {
            writes.push((derived.aspect, derived_value(&derived.source, slots)));
        }
        Ok(writes)
    }

    /// The declared slots of a stored row aspect, with each side field read
    /// by `side`.
    pub(crate) fn slots(
        &self,
        row: &[Value],
        mut side: impl FnMut(SchemaAspectId) -> Result<Option<Value>, Error>,
    ) -> Result<Vec<Option<Value>>, Error> {
        let mut slots = Vec::with_capacity(self.fields.len());
        for (index, field) in self.fields.iter().enumerate() {
            let slot = match (self.side_of(index), row.get(index)) {
                (Some(aspect), _) => side(aspect)?,
                (None, Some(value)) if holds(field.shape().kind(), value) => Some(value.clone()),
                _ => None,
            };
            slots.push(slot);
        }
        Ok(slots)
    }
}

/// A key aspect over sensitive fields is itself sensitive, and one over a
/// capability field is gated by that capability; a key over fields gated
/// differently is refused, since no one policy would disclose it.
fn key_policy(
    name: &'static str,
    fields: &[FieldDecl],
    keys: &[usize],
) -> Result<FieldPolicy, Error> {
    FieldPolicy::strictest(
        (keys.iter())
            .filter_map(|key| fields.get(*key))
            .map(|field| field.shape().policy()),
    )
    .ok_or_else(|| {
        Error::unsupported(
            name,
            "a key over fields gated differently (sensitive and a capability, or two capabilities) has no one disclosure",
        )
    })
}

fn unique_digest(
    key: &UniqueKey,
    slots: &[Option<Value>],
    parent: Option<EntityId>,
) -> Result<Option<Value>, Error> {
    let mut hash = Derivation::new(Domain::Unique);
    if key.with_parent {
        let Some(parent) = parent else {
            return Ok(None);
        };
        hash = hash.framed(encode_column(&Value::Entity(parent))?.as_bytes());
    }
    for field in &key.fields {
        let Some(Some(value)) = slots.get(*field) else {
            return Ok(None);
        };
        hash = hash.framed(encode_column(value)?.as_bytes());
    }
    let digest = InlineBytes::from_array(&hash.finish());
    Ok(Some(Value::Bytes(digest)))
}

fn derived_value(source: &Derived, slots: &[Option<Value>]) -> Option<Vec<Value>> {
    match source {
        Derived::Field(field) => slots
            .get(*field)
            .cloned()
            .flatten()
            .map(|value| vec![value]),
        Derived::Corners { field, axes } => slots
            .get(*field)
            .and_then(Option::as_ref)
            .and_then(|value| super::spatial::corners(value, *axes)),
        Derived::Joined(fields) => {
            let texts: Vec<&str> = fields
                .iter()
                .filter_map(|field| match slots.get(*field) {
                    Some(Some(Value::Text(text))) => Some(text.as_str()),
                    _ => None,
                })
                .collect();
            (!texts.is_empty()).then(|| vec![Value::Text(texts.join("\n"))])
        }
    }
}
