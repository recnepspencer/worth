//! Row traits, slot decoding, schema lowering, and broken-name policy.

use worth_authz::RowShape;
use worth_value::{FieldDescriptor, SchemaDescriptor, Value};

use super::FieldDecl;
use crate::field::FieldType;
use crate::Error;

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
    /// Whether requesting an answer for this row stages an external job.
    const DISPATCHES_JOB: bool = false;

    /// Locate a failed typed conversion without retaining the rejected value.
    fn invalid_input(_slots: &[Option<Value>]) -> Option<&'static FieldDecl> {
        None
    }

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

    pub fn atomic_input<T: worth_value::WorthBinaryValue>(&self, index: usize) -> Result<T, Error> {
        let slot = self
            .slots
            .get(index)
            .and_then(Option::as_ref)
            .ok_or_else(|| Error::MissingField {
                field: self
                    .fields
                    .get(index)
                    .map_or(self.row, FieldDecl::name)
                    .to_owned(),
            })?;
        crate::field::decode_atomic(slot)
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
