//! The one schema descriptor and the one vocabulary of declared schema laws.

mod laws;

pub use laws::{
    validate_follow_route, ChangedRow, ContinuityRule, DeleteRule, EdgeDirection, FollowRouteFault,
    GraphBreach, GraphLaw, InvariantScope, MergeLaw, RefMove, MAX_FOLLOW_HOPS,
};

use crate::codec::{ColumnReader, ColumnWriter, TypeFingerprint, WorthBinaryValue};
use crate::{Error, Value, ValueKind};

/// One declared field of a schema.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FieldDescriptor {
    pub name: String,
    pub kind: ValueKind,
    pub optional: bool,
    /// The declared layout of an opaque byte payload field.
    pub opaque: Option<OpaqueLayout>,
}

impl FieldDescriptor {
    pub fn required(name: impl Into<String>, kind: ValueKind) -> Self {
        Self {
            name: name.into(),
            kind,
            optional: false,
            opaque: None,
        }
    }

    pub fn optional(name: impl Into<String>, kind: ValueKind) -> Self {
        Self {
            name: name.into(),
            kind,
            optional: true,
            opaque: None,
        }
    }

    /// The field holds the opaque payload type `payload` names, if any:
    /// its declared layout is recorded.
    pub fn holding(self, payload: Option<TypeFingerprint>) -> Self {
        Self {
            opaque: payload.and_then(OpaqueLayout::of),
            ..self
        }
    }
}

/// The declared namespace, layout and byte bound of an opaque payload
/// type, as `#[worth(opaque(..))]` gave them.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OpaqueLayout {
    pub namespace: String,
    pub layout: u16,
    pub max_bytes: u64,
}

impl OpaqueLayout {
    /// The layout of the opaque payload type `identity` names, if it is one.
    pub fn of(identity: TypeFingerprint) -> Option<Self> {
        let max_bytes = identity.opaque_max_bytes()?;
        Some(Self {
            namespace: identity.namespace().to_owned(),
            layout: identity.version(),
            max_bytes: worth_id::usize_to_u64(max_bytes),
        })
    }
}

/// A named, versioned record shape: its fields in declaration order.
///
/// Field names are unique and non-empty, which the constructor checks once;
/// rows are admitted against the descriptor before they are stored.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SchemaDescriptor {
    name: String,
    version: u16,
    fields: Vec<FieldDescriptor>,
}

impl SchemaDescriptor {
    pub fn new(
        name: impl Into<String>,
        version: u16,
        fields: Vec<FieldDescriptor>,
    ) -> Result<Self, Error> {
        let name = name.into();
        if name.is_empty() {
            return Err(Error::SchemaMismatch {
                field: String::new(),
                reason: "a schema needs a non-empty name",
            });
        }
        for (index, field) in fields.iter().enumerate() {
            if field.name.is_empty()
                || fields
                    .iter()
                    .take(index)
                    .any(|seen| seen.name == field.name)
            {
                return Err(Error::SchemaMismatch {
                    field: field.name.clone(),
                    reason: "field names must be non-empty and unique",
                });
            }
        }
        Ok(Self {
            name,
            version,
            fields,
        })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn version(&self) -> u16 {
        self.version
    }

    pub fn fields(&self) -> &[FieldDescriptor] {
        &self.fields
    }

    /// The position and declaration of the field called `name`.
    pub fn field(&self, name: &str) -> Option<(usize, &FieldDescriptor)> {
        self.fields
            .iter()
            .enumerate()
            .find(|(_, field)| field.name == name)
    }

    /// Admits a row only if it has one slot per field, every present value
    /// has the declared kind, and every required field is present.
    pub fn admit(&self, row: &[Option<Value>]) -> Result<(), Error> {
        if row.len() != self.fields.len() {
            return Err(Error::SchemaMismatch {
                field: self.name.clone(),
                reason: "row arity differs from the schema's field count",
            });
        }
        for (field, slot) in self.fields.iter().zip(row) {
            let reason = match slot {
                None if !field.optional => "required field is absent",
                Some(value) if value.kind() != field.kind => {
                    "value kind differs from the declared kind"
                }
                _ => continue,
            };
            return Err(Error::SchemaMismatch {
                field: field.name.clone(),
                reason,
            });
        }
        Ok(())
    }
}

impl WorthBinaryValue for FieldDescriptor {
    const FINGERPRINT: TypeFingerprint =
        TypeFingerprint::__derived_new("worth.field_descriptor", 1)
            .__derived_field("name", String::FINGERPRINT)
            .__derived_field("kind", ValueKind::FINGERPRINT)
            .__derived_field("optional", bool::FINGERPRINT)
            .__derived_field("opaque", Option::<OpaqueLayout>::FINGERPRINT);
    const MIN_WIRE_BYTES: usize = 7;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        out.write(&self.name)?;
        out.write(&self.kind)?;
        out.write(&self.optional)?;
        out.write(&self.opaque)
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, Error> {
        Ok(Self {
            name: input.read()?,
            kind: input.read()?,
            optional: input.read()?,
            opaque: input.read()?,
        })
    }
}

impl WorthBinaryValue for OpaqueLayout {
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::__derived_new("worth.opaque_layout", 1)
        .__derived_field("namespace", String::FINGERPRINT)
        .__derived_field("layout", u16::FINGERPRINT)
        .__derived_field("max_bytes", u64::FINGERPRINT);
    const MIN_WIRE_BYTES: usize = 14;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        out.write(&self.namespace)?;
        out.write(&self.layout)?;
        out.write(&self.max_bytes)
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, Error> {
        Ok(Self {
            namespace: input.read()?,
            layout: input.read()?,
            max_bytes: input.read()?,
        })
    }
}

impl WorthBinaryValue for SchemaDescriptor {
    const FINGERPRINT: TypeFingerprint =
        TypeFingerprint::__derived_new("worth.schema_descriptor", 1)
            .__derived_field("name", String::FINGERPRINT)
            .__derived_field("version", u16::FINGERPRINT)
            .__derived_field("fields", Vec::<FieldDescriptor>::FINGERPRINT);
    const MIN_WIRE_BYTES: usize = 10;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        out.write(&self.name)?;
        out.write(&self.version)?;
        out.write(&self.fields)
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, Error> {
        let name: String = input.read()?;
        let version = input.read()?;
        Self::new(name, version, input.read()?)
    }
}
