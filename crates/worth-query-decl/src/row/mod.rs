//! Declared row shapes: the fields of an entity, record, relation edge or
//! action input, lowered to the one schema descriptor.

use worth_authz::{Ability, FieldPolicy, RowShape};
use worth_value::{FieldDescriptor, SchemaDescriptor, TypeFingerprint, Value};

use crate::field::{FieldShape, FieldType};
use crate::Error;

mod field_ref;

pub use field_ref::{FieldId, FieldRef};

/// One declared field: its name and its type's shape.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FieldDecl {
    name: &'static str,
    shape: FieldShape,
    identity: TypeFingerprint,
}

impl FieldDecl {
    /// The field `name` of Rust type `T`.
    pub const fn of<T: FieldType>(name: &'static str) -> Self {
        Self {
            name,
            shape: T::SHAPE,
            identity: T::IDENTITY,
        }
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

    /// Discloses the field only to audiences that may read the row and hold
    /// the domain ability `capability` on it; reading sensitive fields
    /// alone never discloses it. A secret field stays secret. Refused, in a
    /// constant, for a built-in ability: only a domain ability gates a field.
    pub const fn capability(self, capability: Ability) -> Self {
        let Ability::Custom(capability) = capability else {
            panic!("a capability field is gated by a domain ability");
        };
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
    /// The persisted name; renaming the Rust type never changes it.
    const NAME: &'static str;
    const VERSION: u16;
    const FIELDS: &'static [FieldDecl];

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
                field: R::NAME.to_owned(),
                reason: "row arity differs from the declared field count",
            }));
        }
        Ok(Self {
            row: R::NAME,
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
            if shape.is_optional() {
                FieldDescriptor::optional(field.name(), shape.kind())
            } else {
                FieldDescriptor::required(field.name(), shape.kind())
            }
        })
        .collect();
    Ok(SchemaDescriptor::new(name, version, fields)?)
}

/// The disclosure shape of `fields`, in column order.
pub(crate) fn row_shape(fields: &[FieldDecl]) -> RowShape {
    RowShape::new(fields.iter().map(|field| field.shape().policy()))
}
