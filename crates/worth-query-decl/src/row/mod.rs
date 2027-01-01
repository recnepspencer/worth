//! Declared row shapes: the fields of an entity, record, relation edge or
//! action input, lowered to the one schema descriptor.

use worth_authz::{AbilityId, FieldPolicy};
use worth_value::{MergeLaw, TypeFingerprint, ValueKind};

use crate::field::{FieldShape, FieldType, SetMembers, StructVisitor};

mod field_ref;
mod slots;
mod view;

pub(crate) use field_ref::declared_field;
pub use field_ref::{FieldId, FieldMarker, FieldRef, FieldSlot, GroupField};
pub(crate) use slots::{lower, row_shape};
pub use slots::{OnBroken, RowSlots, WorthRow};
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

/// Initial slot value encoded lazily; equality compares the encoded slot,
/// never the function pointer address.
#[derive(Clone, Copy)]
struct InitialValue(fn() -> Result<Option<worth_value::Value>, crate::Error>);

impl std::fmt::Debug for InitialValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("InitialValue").field(&(self.0)()).finish()
    }
}

impl PartialEq for InitialValue {
    fn eq(&self, other: &Self) -> bool {
        (self.0)() == (other.0)()
    }
}

impl Eq for InitialValue {}

/// One declared field: its name and its type's shape.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FieldDecl {
    wire: Option<&'static str>,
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
    snapshot: Option<&'static str>,
    written_by: &'static [&'static str],
    initial: Option<InitialValue>,
    actor: bool,
    address: bool,
    structs: StructVisitor,
}

impl FieldDecl {
    /// The field `name` of Rust type `T`.
    pub const fn of<T: crate::field::StoredField>(name: &'static str) -> Self {
        Self {
            name,
            wire: None,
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
            snapshot: None,
            written_by: &[],
            initial: None,
            actor: false,
            address: false,
            structs: StructVisitor::of::<T>(),
        }
    }

    /// A binary action input whose owner lives above declaration storage.
    pub const fn atomic_input<T: worth_value::WorthBinaryValue>(name: &'static str) -> Self {
        Self {
            identity: T::FINGERPRINT,
            shape: FieldShape::atomic(),
            ..Self::of::<[u8; 32]>(name)
        }
    }
    /// This field participates in the permanent row address.
    pub const fn address(self) -> Self {
        Self {
            address: true,
            ..self
        }
    }
    pub const fn is_address(&self) -> bool {
        self.address
    }

    /// External spelling only. Persisted schemas keep the declared field name.
    pub const fn wire(mut self, name: &'static str) -> Self {
        self.wire = Some(name);
        self
    }
    pub const fn wire_name(&self) -> &'static str {
        match self.wire {
            Some(name) => name,
            None => self.name,
        }
    }

    /// Restricts writes of this field to the listed action names (and `Transition`).
    pub const fn written_by(self, writers: &'static [&'static str]) -> Self {
        Self {
            written_by: writers,
            ..self
        }
    }

    /// The action names authorized to write this field; empty means unrestricted.
    pub const fn written_by_actions(&self) -> &'static [&'static str] {
        self.written_by
    }

    /// Declares the required initial value when an unlisted action inserts a row.
    pub const fn initial(
        self,
        encode: fn() -> Result<Option<worth_value::Value>, crate::Error>,
    ) -> Self {
        Self {
            initial: Some(InitialValue(encode)),
            ..self
        }
    }

    /// Whether this field has a declared `initial = ...` value.
    pub const fn has_initial(&self) -> bool {
        self.actor || self.initial.is_some()
    }

    pub const fn initial_actor(self) -> Self {
        Self {
            actor: true,
            ..self
        }
    }
    pub const fn initializes_actor(&self) -> bool {
        self.actor
    }

    /// Evaluates the declared `initial = ...` slot value, if any.
    pub fn initial_value(&self) -> Result<Option<Option<worth_value::Value>>, crate::Error> {
        self.initial.map(|init| (init.0)()).transpose()
    }

    /// Explicit opt-in for storing a frozen copy of a derived producer/recipe
    /// output struct in an authored entity or action field.
    pub const fn snapshot(self, reason: &'static str) -> Self {
        Self {
            snapshot: Some(reason),
            ..self
        }
    }

    pub const fn snapshot_reason(&self) -> Option<&'static str> {
        self.snapshot
    }

    pub(crate) fn visit_derived_structs(&self, visit: &mut dyn FnMut(TypeFingerprint)) {
        self.structs.visit(visit);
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
