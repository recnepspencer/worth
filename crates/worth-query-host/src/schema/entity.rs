//! One entity lowered to relational aspects. Every declared field is its
//! own single-field aspect, identified by the entity's name, the field's
//! name and its value kind, and merged by the field's own law: three-way,
//! a counter's sum, last-writer-wins, an additive set's members, prefer-
//! richer, or manual resolution. Beside the fields: the owner aspect of an
//! owned row, and one key aspect per uniqueness constraint, a projection
//! the spine settles (as it does the aspects only a composite index needs).
//! One reverse registry names the field of every field aspect, for
//! conflicts, attribution and witnesses.

use std::collections::BTreeMap;

use worth_authz::FieldPolicy;
use worth_id::{SchemaAspectId, TableId};

use worth_query_decl::{
    EntityDecl, FieldDecl, FieldId, Formula, ManualCondition, MergeLaw, SetMembers, WorthEntity,
    WorthRow,
};
use worth_relational::{
    AspectDecl, ManualField, ManualSides, RelationDecl, SchemaBuilder, UniqueDecl,
};
use worth_value::{GraphLaw, TypeFingerprint, ValueKind};

use super::ids::{aspect_id, field_aspect_id};
use super::projection::Projection;
use crate::Error;
use worth_id::name_id;

/// A uniqueness constraint: its key's digest ([`Projection::Key`]) lives
/// in its own one-field aspect, settled by the spine, which the relational
/// unique constraint guards.
#[derive(Clone, Debug)]
pub(crate) struct UniqueKey {
    pub(crate) aspect: SchemaAspectId,
    pub(crate) key: Projection,
}

/// An owned row's parent: an owning edge parent → child, and the parent
/// recorded on the child so invariants can name it from the key alone.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Owner {
    pub(crate) relation: u32,
    pub(crate) aspect: SchemaAspectId,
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
    registry: BTreeMap<SchemaAspectId, FieldId>,
    pub(crate) uniques: Vec<UniqueKey>,
    pub(crate) owner: Option<Owner>,
    /// An identified edge's endpoints aspect, `[from, to]`.
    pub(crate) endpoints: Option<SchemaAspectId>,
    /// Where the rows stand in a co-disclosure class, if in one.
    pub(crate) class: Option<super::ClassSide>,
    /// Each formula field's evaluated-value aspect, by field.
    pub(crate) evaluated: BTreeMap<usize, SchemaAspectId>,
    /// Each derived field's admitted formula, by field.
    pub(crate) derivations: BTreeMap<usize, Formula>,
}

/// The aspect declaration of one field: its disclosure policy and its law.
fn field_aspect(
    condition: Option<&ManualCondition>,
    table: TableId,
    aspect: SchemaAspectId,
    field: &FieldDecl,
) -> AspectDecl {
    let shape = field.shape();
    let decl = AspectDecl::field(aspect, table, shape.policy());
    let decl = match shape.merge() {
        MergeLaw::Manual => {
            let mut manual = ManualField::new();
            if let Some(condition) = condition.cloned() {
                manual = manual.when(move |sides: ManualSides<'_>| {
                    condition.escalates([sides.base, sides.ours, sides.theirs])
                });
            }
            if let Some(ability) = shape.resolution_ability() {
                manual = manual.resolved_by(ability);
            }
            decl.manual(manual)
        }
        MergeLaw::ThreeWay
        | MergeLaw::DeltaSum
        | MergeLaw::LastWriterWins
        | MergeLaw::AdditiveSet
        | MergeLaw::PreferRicher => decl.merged(shape.merge()),
    };
    if field.is_public_projection() {
        decl.public_projection(field.identity().identity_tag())
    } else {
        decl
    }
}

impl EntityLayout {
    /// Admits `R`, a typed row standing for this entity: it names this
    /// entity's table and its fields, which its field references check
    /// against, hold the registered field types, position by position. A
    /// row type that only shares this entity's name, and so its table,
    /// would otherwise reach the registered fields through references of
    /// its own.
    pub(crate) fn admit_row_type<R: WorthEntity>(&self) -> Result<(), Error> {
        if R::ENTITY.table() != self.table || !self.holds_fields_of::<R>() {
            return Err(Error::unsupported(
                self.name,
                "a row type standing for this entity names another table or declares other field types; use the registered entity",
            ));
        }
        Ok(())
    }

    /// Whether `R` declares the registered field types, by position.
    pub(crate) fn holds_fields_of<R: WorthRow>(&self) -> bool {
        let same = |(typed, registered): (&FieldDecl, &FieldDecl)| {
            typed.identity().identity_tag() == registered.identity().identity_tag()
        };
        R::FIELDS.len() == self.fields.len() && R::FIELDS.iter().zip(self.fields).all(same)
    }

    /// Admits a typed reference to `field` whose stored bytes are compared
    /// or keyed: it names the registered field's own type, and that type
    /// keeps one stored layout, so the bytes stand for the value.
    pub(crate) fn admit_byte_use(
        &self,
        field: usize,
        identity: TypeFingerprint,
    ) -> Result<(), Error> {
        let registered = (self.fields.get(field)).ok_or(Error::unsupported(
            self.name,
            "a field past the entity's declared fields",
        ))?;
        if registered.identity().identity_tag() != identity.identity_tag() {
            return Err(Error::unsupported(
                registered.name(),
                "a row type named after this entity holds another type here; use the registered entity's field constants",
            ));
        }
        if registered.identity().evolves() {
            return Err(Error::unsupported(
                registered.name(),
                "the field holds an evolving type, whose earlier layouts stay stored as written; compare its values, never its bytes",
            ));
        }
        Ok(())
    }

    /// The layout of rows of `table` holding `fields`, one aspect each,
    /// with no key, owner or derived aspect: an entity's fields, or an
    /// identified edge's payload. An `isolated` row keeps its entity
    /// references inside its partition.
    pub(super) fn fields_of(
        program: &worth_query_decl::ProgramDecl,
        (name, table): (&'static str, TableId),
        fields: &'static [FieldDecl],
        isolated: bool,
    ) -> Result<(Self, Vec<AspectDecl>), Error> {
        let mut aspects = Vec::with_capacity(fields.len());
        let (mut slots, mut registry) = (Vec::with_capacity(fields.len()), BTreeMap::new());
        for (index, field) in fields.iter().enumerate() {
            let aspect = field_aspect_id(name, field);
            let position = u16::try_from(index)
                .map_err(|_| Error::unsupported(name, "field position exceeds u16"))?;
            if registry
                .insert(aspect, FieldId::new(name, position))
                .is_some()
            {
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
            let lowered = match field.is_derived() {
                true => AspectDecl::fields(aspect, table, &[field.shape().policy()]),
                false => field_aspect(program.manual_condition(name, index), table, aspect, field),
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
            class: None,
            evaluated: BTreeMap::new(),
            derivations: BTreeMap::new(),
        };
        Ok((layout, aspects))
    }

    /// The layout of an identified edge's rows: its payload fields, and
    /// its endpoints in one two-field three-way aspect the edge follows.
    pub(super) fn edge_of(
        program: &worth_query_decl::ProgramDecl,
        (name, table): (&'static str, TableId),
        payload: &'static [FieldDecl],
    ) -> Result<(Self, Vec<AspectDecl>), Error> {
        let (mut layout, mut aspects) = Self::fields_of(program, (name, table), payload, false)?;
        let endpoints = endpoints_aspect(name);
        aspects.push(AspectDecl::fields(
            endpoints,
            table,
            &[FieldPolicy::Open, FieldPolicy::Open],
        ));
        layout.endpoints = Some(endpoints);
        Ok((layout, aspects))
    }

    pub(super) fn lower(
        program: &worth_query_decl::ProgramDecl,
        decl: &EntityDecl,
    ) -> Result<(Self, Vec<AspectDecl>), Error> {
        let (name, table, fields) = (decl.name(), decl.table(), decl.field_decls());
        let (mut layout, mut aspects) =
            Self::fields_of(program, (name, table), fields, decl.is_partition_isolated())?;
        let owner = decl.owner().map(|_| Owner {
            relation: name_id("owned", name),
            aspect: aspect_id(name, "owner", 0),
        });
        if matches!(decl.emission_key(), Some((_, true))) {
            aspects.push(AspectDecl::field(
                aspect_id(name, "emitted-key", 0),
                table,
                FieldPolicy::Open,
            ));
        }
        let mut uniques = Vec::new();
        for (index, unique) in decl.unique_decls().iter().enumerate() {
            let keys: Vec<usize> = unique.fields().collect();
            let aspect = aspect_id(name, "unique", index);
            let policy = key_policy(name, fields, &keys)?;
            aspects.push(AspectDecl::field(aspect, table, policy));
            let key = Projection::Key {
                fields: layout.slots_of(&keys)?,
                parent: None,
            };
            uniques.push(UniqueKey { aspect, key });
        }
        if let Some(owner) = owner {
            aspects.push(AspectDecl::field(owner.aspect, table, FieldPolicy::Open));
        }
        let owned_key = decl.owner().and_then(|declared| declared.key());
        if let (Some(owner), Some(key)) = (owner, owned_key) {
            let aspect = aspect_id(name, "owned-key", key);
            let policy = key_policy(name, fields, &[key])?;
            aspects.push(AspectDecl::field(aspect, table, policy));
            let key = Projection::Key {
                fields: vec![layout.slot(key)?],
                parent: Some(owner.aspect),
            };
            uniques.push(UniqueKey { aspect, key });
        }
        (layout.uniques, layout.owner) = (uniques, owner);
        Ok((layout, aspects))
    }

    /// Declares the layout's uniqueness, each key settled by the spine, and
    /// ownership on `builder`.
    pub(super) fn constrain(
        &self,
        decl: &EntityDecl,
        mut builder: SchemaBuilder,
        parent: Option<TableId>,
    ) -> SchemaBuilder {
        if matches!(decl.emission_key(), Some((_, true))) {
            builder = builder.unique(UniqueDecl::new(aspect_id(decl.name(), "emitted-key", 0), 0));
        }
        let globals = decl.unique_decls().iter().map(|u| u.is_global());
        for (key, global) in self
            .uniques
            .iter()
            .zip(globals.chain(std::iter::repeat(false)))
        {
            let unique = UniqueDecl::new(key.aspect, 0);
            builder = builder.unique(if global { unique.global() } else { unique });
            builder = builder.derived(key.key.clone().settled_into(key.aspect));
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

    /// The slot field `field` is stored in.
    pub(crate) fn slot(&self, field: usize) -> Result<FieldSlot, Error> {
        self.slots.get(field).copied().ok_or(Error::unsupported(
            self.name,
            "a field past the entity's declared fields",
        ))
    }

    /// The aspect field `field` is stored in.
    pub(crate) fn aspect_of(&self, field: usize) -> Result<SchemaAspectId, Error> {
        Ok(self.slot(field)?.aspect)
    }

    /// The slots of `fields`, in order.
    pub(crate) fn slots_of(&self, fields: &[usize]) -> Result<Vec<FieldSlot>, Error> {
        fields.iter().map(|field| self.slot(*field)).collect()
    }

    /// The declared field stored in `aspect`, when it is a field aspect.
    pub(crate) fn field_of(&self, aspect: SchemaAspectId) -> Option<usize> {
        self.field_id(aspect).map(FieldId::index)
    }

    pub(crate) fn field_id(&self, aspect: SchemaAspectId) -> Option<FieldId> {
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

impl super::Lowered {
    /// Settled outputs on this table, including those without a field slot.
    pub(crate) fn table_outputs(
        &self,
        table: TableId,
    ) -> impl Iterator<Item = SchemaAspectId> + '_ {
        self.produced
            .values()
            .filter_map(move |&(owner, aspect)| (owner == table).then_some(aspect))
    }
}
