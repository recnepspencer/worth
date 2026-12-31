//! Declared row shapes: the fields of an entity, record, relation edge or
//! action input, lowered to the one schema descriptor.

use worth_authz::{AbilityId, FieldPolicy, RowShape};
use worth_value::{FieldDescriptor, MergeLaw, SchemaDescriptor, TypeFingerprint, Value, ValueKind};

use crate::field::{FieldShape, FieldType, SetMembers};
use crate::Error;

mod field_ref;
mod view;

pub(crate) use field_ref::declared_field;
pub use field_ref::{FieldId, FieldRef};
pub use view::{disclosed_slot, Disclosed, Seal, Sealed, Shown, ViewSlots};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Posture {
    Inferred,
    Weak(&'static str),
    Named(
        usize,
        &'static crate::naming::NamingSchemeDecl,
        crate::row::OnBroken,
        Option<usize>,
    ),
    Standing(usize),
    Link(&'static str, std::any::TypeId, std::any::TypeId),
}

/// One declared field: its name and its type's shape.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FieldDecl {
    name: &'static str,
    shape: FieldShape,
    content: crate::field::__DerivedLayout,
    pub(crate) structural: bool,
    pub(crate) target_type: Option<std::any::TypeId>,
    pub(crate) posture: Posture,
    public_projection: bool,
    identity: TypeFingerprint,
    members: Option<SetMembers>,
    cross_partition: bool,
    derived: Option<&'static str>,
    formula: Option<ValueKind>,
    answer_ref: bool,
}

impl FieldDecl {
    /// The field `name` of Rust type `T`.
    pub const fn of<T: crate::field::StoredField>(name: &'static str) -> Self {
        Self {
            name,
            shape: T::SHAPE,
            content: T::CONTENT,
            structural: <T::Storage as crate::field::__DerivedKind>::STRUCTURAL,
            target_type: T::REFERENCE_TARGET,
            posture: Posture::Inferred,
            public_projection: false,
            identity: T::IDENTITY,
            members: None,
            cross_partition: false,
            derived: None,
            formula: T::FORMULA,
            answer_ref: T::ANSWER_REF,
        }
    }

    /// Whether a case must verify this slot as an answer reference.
    pub const fn is_answer_ref(&self) -> bool {
        self.answer_ref
    }

    pub const fn references(&self) -> worth_value::References {
        self.content.references
    }

    pub(crate) const fn contains_name(&self) -> bool {
        self.content.names
    }

    pub const fn contains_label(&self) -> bool {
        self.content.labels
    }

    pub(crate) const fn classified(self, posture: Posture) -> Self {
        assert!(
            matches!(self.posture, Posture::Inferred),
            "a reference has one posture"
        );
        Self { posture, ..self }
    }

    #[doc(hidden)]
    pub const fn standing_for(self, source: usize) -> Self {
        self.classified(Posture::Standing(source))
    }

    #[doc(hidden)]
    pub const fn check_name(self) -> Self {
        assert!(
            (!matches!(self.shape.kind(), ValueKind::Name) && !self.contains_name())
                || matches!(self.posture, Posture::Named(..)),
            "persistent names require a top-level NamedRef<S> with on_broken and standing"
        );
        assert!(
            (self.identity.identity_tag() == crate::NameStanding::IDENTITY.identity_tag()
                || self.identity.identity_tag()
                    == Option::<crate::NameStanding>::IDENTITY.identity_tag())
                == matches!(self.posture, Posture::Standing(_)),
            "a standing field must be a NameStanding paired with a named field"
        );
        self
    }

    /// The source field whose exact resolution this standing stores.
    pub const fn standing_source(&self) -> Option<usize> {
        if let Posture::Standing(index) = self.posture {
            Some(index)
        } else {
            None
        }
    }

    /// The scheme to verify for a typed name.
    pub const fn name_scheme(&self) -> Option<&'static crate::naming::NamingSchemeDecl> {
        if let Posture::Named(_, scheme, ..) = self.posture {
            Some(scheme)
        } else {
            None
        }
    }

    pub const fn pick(&self) -> Option<(usize, crate::row::OnBroken, Option<usize>)> {
        if let Posture::Named(slot, _, policy, within) = self.posture {
            Some((slot, policy, within))
        } else {
            None
        }
    }

    /// Only settlement writes this slot.
    pub const fn is_derived(&self) -> bool {
        self.derived.is_some() || self.standing_source().is_some()
    }

    /// Whether the field's value is supplied by settlement. This includes
    /// derived expressions, name standings and the result of an authored formula.
    pub const fn is_computed(&self) -> bool {
        self.is_derived() || self.formula().is_some()
    }

    pub const fn weak_ref(self, reason: &'static str) -> Self {
        self.classified(Posture::Weak(reason))
    }

    pub const fn linked_relation(&self) -> Option<&'static str> {
        if let Posture::Link(name, ..) = self.posture {
            Some(name)
        } else {
            None
        }
    }

    /// Publish this field and its presence as a linked producer input.
    pub const fn public_projection(self) -> Self {
        Self {
            public_projection: true,
            ..self
        }
    }

    pub const fn is_public_projection(&self) -> bool {
        self.public_projection
    }

    /// A field the commit computes from `expression` over the row's other
    /// fields (and, for a row disclosed with an owner, the owner's fields
    /// through the field naming it): never written, settled in the commit
    /// that changes what it reads. See [`crate::lowering::Formula`].
    pub const fn derived(self, expression: &'static str) -> Self {
        Self {
            derived: Some(expression),
            ..self
        }
    }

    /// The expression a derived field is computed from.
    pub const fn derivation(&self) -> Option<&'static str> {
        self.derived
    }

    /// The kind a [`crate::field::FormulaField`] evaluates to, when it is one: its
    /// stored value is the formula's source text.
    pub const fn formula(&self) -> Option<ValueKind> {
        self.formula
    }

    /// An entity reference that may name a row of another disclosure scope,
    /// even on a partition-isolated entity.
    pub const fn cross_partition(self) -> Self {
        Self {
            cross_partition: true,
            ..self
        }
    }

    pub const fn is_cross_partition(&self) -> bool {
        self.cross_partition
    }

    /// Merges concurrent changes by `law` (last-writer-wins or
    /// prefer-richer). A counter merges by summing and takes no law.
    pub const fn merged(self, law: MergeLaw) -> Self {
        assert!(
            !matches!(self.shape.merge(), MergeLaw::DeltaSum),
            "a counter merges by summing; it takes no merge law"
        );
        Self {
            shape: self.shape.merged(law),
            ..self
        }
    }

    /// Merges the set field as an additive set of `members`: concurrent
    /// additions both land.
    pub const fn additive_set(self, members: SetMembers) -> Self {
        Self {
            members: Some(members),
            ..self.merged(MergeLaw::AdditiveSet)
        }
    }

    /// Refuses a field a fold cannot read as one value every row stores.
    /// An unset optional has no value and a set stores one per member, so
    /// a reader denied the field could tell either from its answer.
    pub(crate) const fn admit_fold_input(&self) {
        assert!(
            !self.shape.is_optional(),
            "a fold input must be non-optional"
        );
        assert!(
            self.members.is_none(),
            "a fold input must not be an additive set"
        );
    }

    /// How an additive-set field splits into members, when it is one.
    pub const fn members(&self) -> Option<SetMembers> {
        self.members
    }

    /// Discloses the field only to audiences that may read sensitive fields.
    /// A secret field stays secret.
    pub const fn sensitive(self) -> Self {
        let shape = match self.shape.policy() {
            FieldPolicy::Secret | FieldPolicy::Capability(_) => self.shape,
            FieldPolicy::Open | FieldPolicy::Sensitive => {
                self.shape.disclosed(FieldPolicy::Sensitive)
            }
        };
        Self { shape, ..self }
    }

    /// Never merged automatically; see [`FieldShape::manual`].
    pub const fn manual(self) -> Self {
        Self {
            shape: self.shape.manual(),
            ..self
        }
    }

    /// Manual while `expression` holds; see [`FieldShape::manual_when`].
    pub const fn manual_when(self, expression: &'static str) -> Self {
        Self {
            shape: self.shape.manual_when(expression),
            ..self
        }
    }

    /// Resolving needs `ability`; see [`FieldShape::resolved_by`].
    pub const fn resolved_by(self, ability: AbilityId) -> Self {
        Self {
            shape: self.shape.resolved_by(ability),
            ..self
        }
    }

    /// Discloses the field only to audiences that may read the row and hold
    /// the domain ability in slot `capability` on it; reading sensitive
    /// fields alone never discloses it. A secret field stays secret.
    pub const fn capability(self, capability: AbilityId) -> Self {
        let shape = match self.shape.policy() {
            FieldPolicy::Secret => self.shape,
            FieldPolicy::Open | FieldPolicy::Sensitive | FieldPolicy::Capability(_) => {
                self.shape.disclosed(FieldPolicy::Capability(capability))
            }
        };
        Self { shape, ..self }
    }

    pub const fn name(&self) -> &'static str {
        self.name
    }

    pub const fn shape(&self) -> FieldShape {
        self.shape
    }

    /// The declared Rust type's [`FieldType::IDENTITY`].
    pub const fn identity(&self) -> TypeFingerprint {
        self.identity
    }
}

/// A type whose fields form one stored row shape.
// v2-guard: law-trait
pub trait WorthRow: Sized + 'static {
    /// Settled rows have a separate reference and read surface.
    type Kind: 'static;
    /// The persisted name, independent of the Rust type name. A field
    /// called `name` has its own typed handle `Self::NAME`.
    const ROW_NAME: &'static str;
    const VERSION: u16;
    const FIELDS: &'static [FieldDecl];
    /// Additional row names automatically written whenever a whole row of
    /// this type is written (such as inline foreign-key relations).
    const INLINE_WRITES: &'static [&'static str] = &[];

    /// One slot per declared field, in declaration order.
    fn into_slots(self) -> Result<Vec<Option<Value>>, Error>;

    /// The typed row of `slots`, refusing a wrong arity or field type.
    fn from_slots(slots: &[Option<Value>]) -> Result<Self, Error>;
}

/// The slots of one row of `R`, read field by field.
pub struct RowSlots<'a> {
    row: &'static str,
    fields: &'static [FieldDecl],
    slots: &'a [Option<Value>],
}

impl<'a> RowSlots<'a> {
    /// Admits `slots` as a row of `R`: exactly one slot per field.
    pub fn admit<R: WorthRow>(slots: &'a [Option<Value>]) -> Result<Self, Error> {
        if slots.len() != R::FIELDS.len() {
            return Err(Error::Value(worth_value::Error::SchemaMismatch {
                field: R::ROW_NAME.to_owned(),
                reason: "row arity differs from the declared field count",
            }));
        }
        Ok(Self {
            row: R::ROW_NAME,
            fields: R::FIELDS,
            slots,
        })
    }

    /// The value of field `index`, decoded as `T`.
    pub fn field<T: FieldType>(&self, index: usize) -> Result<T, Error> {
        let name = self.fields.get(index).map_or(self.row, FieldDecl::name);
        let slot = self.slots.get(index).and_then(Option::as_ref);
        T::read_slot(slot, name).map_err(|error| error.for_field(name))
    }
}

/// Lowers `fields` to the one schema descriptor.
pub(crate) fn lower(
    name: &str,
    version: u16,
    fields: &[FieldDecl],
) -> Result<SchemaDescriptor, Error> {
    let fields = fields
        .iter()
        .map(|field| {
            let shape = field.shape();
            let descriptor = if shape.is_optional() {
                FieldDescriptor::optional(field.name(), shape.kind())
            } else {
                FieldDescriptor::required(field.name(), shape.kind())
            };
            descriptor.holding(shape.opaque)
        })
        .collect();
    Ok(SchemaDescriptor::new(name, version, fields)?)
}

/// The disclosure shape of `fields`, in column order.
pub(crate) fn row_shape(fields: &[FieldDecl]) -> RowShape {
    RowShape::new(fields.iter().map(|field| field.shape().policy()))
}

/// Presentation and release policy when a persistent pick breaks.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OnBroken {
    Ask,
    Block(&'static str),
    Clear,
}
