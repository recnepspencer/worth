//! One entity lowered to relational aspects. Every declared field is its
//! own single-field aspect, identified by the entity's name, the field's
//! name and its value kind, and merged by the field's own law: three-way,
//! a counter's sum, last-writer-wins, an additive set's members, prefer-
//! richer, or manual resolution. Beside the fields: one key aspect per
//! uniqueness constraint, the owner aspect of an owned row, and the derived
//! aspects only a composite index needs (joined text, an interval's two
//! bounds, a box's grid corners). One reverse registry names the field of
//! every field aspect, for conflicts, attribution and witnesses.

use std::collections::BTreeMap;

use worth_authz::FieldPolicy;
use worth_id::{SchemaAspectId, TableId};

use worth_query_decl::{EntityDecl, FieldDecl, Formula, ManualCondition, MergeLaw, SetMembers};
use worth_relational::{
    AspectDecl, AspectMerge, ManualField, ManualSides, RelationDecl, SchemaBuilder, UniqueDecl,
};
use worth_value::{GraphLaw, ValueKind};

use super::ids::{aspect_id, field_aspect_id};
use crate::Error;
use worth_id::name_id;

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

/// What a derived index aspect holds: only what no one field aspect is.
#[derive(Clone, Debug)]
pub(crate) enum Derived {
    /// The text fields joined, for a text index over several fields.
    Joined(Vec<usize>),
    /// An interval index's two bound fields, side by side.
    Interval { start: usize, end: usize },
    /// A `SpatialBox` field of `axes` axes as six integer grid corners.
    Corners { field: usize, axes: u8 },
}

impl Derived {
    /// The fields the derived value is computed from.
    pub(crate) fn inputs(&self) -> Vec<usize> {
        match self {
            Self::Joined(fields) => fields.clone(),
            Self::Interval { start, end } => vec![*start, *end],
            Self::Corners { field, .. } => vec![*field],
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct DerivedAspect {
    pub(crate) aspect: SchemaAspectId,
    pub(crate) source: Derived,
}

/// One declared field's aspect, and how its value is laid into it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct FieldSlot {
    pub(crate) aspect: SchemaAspectId,
    /// An additive set's members codec: the cell holds one value per member.
    pub(crate) members: Option<SetMembers>,
}

/// The aspects one entity's rows are stored in.
#[derive(Clone, Debug)]
pub(crate) struct EntityLayout {
    pub(crate) name: &'static str,
    pub(crate) table: TableId,
    pub(crate) fields: &'static [FieldDecl],
    /// Each declared field's aspect, by field.
    pub(crate) slots: Vec<FieldSlot>,
    /// The field of each field aspect.
    registry: BTreeMap<SchemaAspectId, usize>,
    pub(crate) uniques: Vec<UniqueKey>,
    pub(crate) owner: Option<Owner>,
    /// An identified edge's endpoints aspect, `[from, to]`.
    pub(crate) endpoints: Option<SchemaAspectId>,
    pub(crate) derived: Vec<DerivedAspect>,
    /// Where the rows stand in a co-disclosure class, if in one.
    pub(crate) class: Option<super::ClassSide>,
    /// Each formula field's evaluated-value aspect, by field.
    pub(crate) evaluated: BTreeMap<usize, SchemaAspectId>,
    /// Each derived field's admitted formula, by field.
    pub(crate) derivations: BTreeMap<usize, Formula>,
}

/// The aspect declaration of one field: its disclosure policy and its law.
fn field_aspect(
    table: TableId,
    aspect: SchemaAspectId,
    field: &FieldDecl,
) -> Result<AspectDecl, Error> {
    let shape = field.shape();
    let decl = AspectDecl::field(aspect, table, shape.policy());
    Ok(match shape.merge() {
        MergeLaw::ThreeWay => decl,
        // Assembly admits only an open Int counter.
        MergeLaw::DeltaSum => AspectDecl::counter(aspect, table, i64::MIN, i64::MAX),
        MergeLaw::LastWriterWins => decl.merged(AspectMerge::LastWriterWins),
        MergeLaw::AdditiveSet => decl.merged(AspectMerge::AdditiveSet),
        MergeLaw::PreferRicher => decl.merged(AspectMerge::PreferRicher),
        MergeLaw::Manual => {
            let mut manual = ManualField::new();
            if let Some(source) = shape.manual_condition() {
                let condition = ManualCondition::admit(field.name(), shape.kind(), source)?;
                manual = manual.when(move |sides: ManualSides<'_>| {
                    condition.escalates([sides.base, sides.ours, sides.theirs])
                });
            }
            if let Some(ability) = shape.resolution_ability() {
                manual = manual.resolved_by(ability);
            }
            decl.manual(manual)
        }
    })
}

impl EntityLayout {
    /// The layout of rows of `table` holding `fields`, one aspect each,
    /// with no key, owner or derived aspect: an entity's fields, or an
    /// identified edge's payload. An `isolated` row keeps its entity
    /// references inside its partition.
    pub(super) fn fields_of(
        (name, table): (&'static str, TableId),
        fields: &'static [FieldDecl],
        isolated: bool,
    ) -> Result<(Self, Vec<AspectDecl>), Error> {
        let mut aspects = Vec::with_capacity(fields.len());
        let (mut slots, mut registry) = (Vec::with_capacity(fields.len()), BTreeMap::new());
        for (index, field) in fields.iter().enumerate() {
            let aspect = field_aspect_id(name, field);
            if registry.insert(aspect, index).is_some() {
                return Err(Error::unsupported(
                    field.name(),
                    "two fields of one row derive one aspect; rename one",
                ));
            }
            // A reference, or a set of them, stays in its row's partition.
            let refers = field.shape().kind() == ValueKind::Entity
                || field
                    .members()
                    .is_some_and(|set| set.member() == ValueKind::Entity);
            let isolated = isolated && refers && !field.is_cross_partition();
            // A derived field's aspect is the commit's output, not a write's.
            let lowered = match field.derivation() {
                Some(_) => AspectDecl::fields(aspect, table, &[field.shape().policy()]),
                None => field_aspect(table, aspect, field)?,
            };
            aspects.push(if isolated {
                lowered.isolated()
            } else {
                lowered
            });
            slots.push(FieldSlot {
                aspect,
                members: field.members(),
            });
        }
        let layout = Self {
            name,
            table,
            fields,
            slots,
            registry,
            uniques: Vec::new(),
            owner: None,
            endpoints: None,
            derived: Vec::new(),
            class: None,
            evaluated: BTreeMap::new(),
            derivations: BTreeMap::new(),
        };
        Ok((layout, aspects))
    }

    /// The layout of an identified edge's rows: its payload fields, and
    /// its endpoints in one two-field three-way aspect the edge follows.
    pub(super) fn edge_of(
        (name, table): (&'static str, TableId),
        payload: &'static [FieldDecl],
    ) -> Result<(Self, Vec<AspectDecl>), Error> {
        let (mut layout, mut aspects) = Self::fields_of((name, table), payload, false)?;
        let endpoints = endpoints_aspect(name);
        aspects.push(AspectDecl::fields(
            endpoints,
            table,
            &[FieldPolicy::Open, FieldPolicy::Open],
        ));
        layout.endpoints = Some(endpoints);
        Ok((layout, aspects))
    }

    pub(super) fn lower(decl: &EntityDecl) -> Result<(Self, Vec<AspectDecl>), Error> {
        let (name, table, fields) = (decl.name(), decl.table(), decl.field_decls());
        let (mut layout, mut aspects) =
            Self::fields_of((name, table), fields, decl.is_partition_isolated())?;
        let mut uniques = Vec::new();
        for (index, unique) in decl.unique_decls().iter().enumerate() {
            let keys: Vec<usize> = unique.fields().collect();
            let aspect = aspect_id(name, "unique", index);
            let policy = key_policy(name, fields, &keys)?;
            aspects.push(AspectDecl::field(aspect, table, policy));
            uniques.push(UniqueKey {
                fields: keys,
                with_parent: false,
                aspect,
            });
        }
        let owner = match decl.owner() {
            None => None,
            Some(owner) => {
                let aspect = aspect_id(name, "owner", 0);
                aspects.push(AspectDecl::field(aspect, table, FieldPolicy::Open));
                if let Some(key) = owner.key() {
                    let unique = aspect_id(name, "owned-key", key);
                    let policy = key_policy(name, fields, &[key])?;
                    aspects.push(AspectDecl::field(unique, table, policy));
                    uniques.push(UniqueKey {
                        fields: vec![key],
                        with_parent: true,
                        aspect: unique,
                    });
                }
                Some(Owner {
                    relation: name_id("owned", name),
                    aspect,
                })
            }
        };
        (layout.uniques, layout.owner) = (uniques, owner);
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

    /// The aspect field `field` is stored in.
    pub(crate) fn aspect_of(&self, field: usize) -> Result<SchemaAspectId, Error> {
        (self.slots.get(field))
            .map(|slot| slot.aspect)
            .ok_or(Error::unsupported(
                self.name,
                "a field past the entity's declared fields",
            ))
    }

    /// The declared field stored in `aspect`, when it is a field aspect.
    pub(crate) fn field_of(&self, aspect: SchemaAspectId) -> Option<usize> {
        self.registry.get(&aspect).copied()
    }

    /// Every field aspect, in declaration order.
    pub(crate) fn field_aspects(&self) -> Vec<SchemaAspectId> {
        self.slots.iter().map(|slot| slot.aspect).collect()
    }
}

/// The endpoints aspect of identified relation `name`'s edge rows.
pub(super) fn endpoints_aspect(name: &'static str) -> SchemaAspectId {
    aspect_id(name, "endpoints", 0)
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
