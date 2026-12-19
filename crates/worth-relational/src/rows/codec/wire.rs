//! Canonical column encodings of keys, row versions and row writes, for the
//! WAL and for tree pages.

use std::sync::Arc;

use worth_id::{EntityId, SchemaAspectId, Stamp};
use worth_value::{
    BlobRef, ColumnReader, ColumnWriter, Error, TypeFingerprint, Value, WorthBinaryValue,
};

use super::super::bundle::EntityBundle;
use super::super::cell::{CellFields, Phase, RowVersion, StoredCell};
use super::super::key::{RowKey, Scope, RESERVED_CLUSTERS};
use super::super::spill::{stays_inline, SpillKind, SpillRef, StoredValue};
use crate::pages::{Incoming, Outgoing, PageCodec, Pages};

impl WorthBinaryValue for RowKey {
    const FINGERPRINT: TypeFingerprint =
        TypeFingerprint::__derived_new("worth.relational.row_key", 1)
            .__derived_field("scope", u8::FINGERPRINT)
            .__derived_field("cluster", u64::FINGERPRINT)
            .__derived_field("entity", EntityId::FINGERPRINT)
            .__derived_field("aspect", u32::FINGERPRINT)
            .__derived_field("item", EntityId::FINGERPRINT);
    const MIN_WIRE_BYTES: usize = 1 + 8 + 16 + 4 + 16;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        out.write(&self.scope().tag())?;
        out.write(&self.cluster())?;
        out.write(&self.entity())?;
        out.write(&self.aspect().get())?;
        out.write(&self.item())
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, Error> {
        let scope = match input.read::<u8>()? {
            0 => Scope::Branch,
            1 => Scope::Home,
            2 => Scope::Volatile,
            _ => {
                return Err(Error::OutOfRange {
                    what: "row scope tag",
                })
            }
        };
        let cluster = input.read()?;
        let entity = input.read()?;
        let aspect = SchemaAspectId::new(input.read()?);
        let item = input.read()?;
        Ok(RowKey::new(scope, cluster, entity, aspect).with_item(item))
    }
}

/// One row write as it is logged: the key, the fields (or a delete) and the
/// phase of its commit that wrote it, so replay stamps it exactly as the
/// writer did.
///
/// `restamped` marks a row only the target of a merge or adoption held,
/// which took the landing's clock and kept its value. Nobody wrote it, so
/// taking the landing back or replaying it elsewhere neither judges nor
/// carries it. It is no phase: the phase is part of the row's stamp.
///
/// On the wire it shares the byte saying whether fields follow.
#[derive(Clone, Debug, Eq, PartialEq)]
// v2-guard: plain-data
pub struct LoggedWrite {
    pub key: RowKey,
    pub after: Option<StoredCell>,
    pub phase: Phase,
    pub restamped: bool,
}

impl LoggedWrite {
    /// An authored (phase 0) write, as every home row write is.
    pub fn authored(key: RowKey, after: Option<StoredCell>) -> Self {
        Self {
            key,
            after,
            phase: 0,
            restamped: false,
        }
    }

    /// Whether this writes a row of relational's own with a cold field.
    pub(crate) fn cold(&self) -> bool {
        let cold = |cell: &StoredCell| cell.fields().is_err();
        self.key.cluster() >= RESERVED_CLUSTERS && self.after.as_ref().is_some_and(cold)
    }

    /// Brings such a row's spilled fields into memory: its decoder reads
    /// the fields in place.
    pub(crate) fn warm(&mut self, pages: &Pages) -> Result<(), crate::Error> {
        if self.cold()
            && let Some(cell) = &mut self.after
        {
            *cell = cell.warm(pages)?;
        }
        Ok(())
    }

    /// Every blob the written row keeps alive, explicit or spilled.
    pub fn held_blobs(&self) -> impl Iterator<Item = &worth_value::BlobRef> + '_ {
        self.after.iter().flat_map(StoredCell::held_blobs)
    }
}

/// The flag byte after a logged write's phase.
const FIELDS: u8 = 1;
const RESTAMPED: u8 = 2;

impl WorthBinaryValue for LoggedWrite {
    const FINGERPRINT: TypeFingerprint =
        TypeFingerprint::__derived_new("worth.relational.logged_write", 3)
            .__derived_field("key", RowKey::FINGERPRINT)
            .__derived_field("phase", u16::FINGERPRINT)
            .__derived_field("after", Option::<StoredCell>::FINGERPRINT);
    const MIN_WIRE_BYTES: usize = RowKey::MIN_WIRE_BYTES + 2 + 1;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        out.write(&self.key)?;
        out.write(&self.phase)?;
        let fields = if self.after.is_some() { FIELDS } else { 0 };
        out.write_tag_u8(fields | if self.restamped { RESTAMPED } else { 0 });
        self.after.as_ref().map_or(Ok(()), |after| out.write(after))
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, Error> {
        let key = input.read()?;
        let phase = input.read()?;
        let flags = input.read_tag_u8()?;
        if flags & !(FIELDS | RESTAMPED) != 0 {
            return Err(Error::OutOfRange {
                what: "row write flags",
            });
        }
        let after = match flags & FIELDS {
            0 => None,
            _ => Some(input.read()?),
        };
        Ok(Self {
            key,
            after,
            phase,
            restamped: flags & RESTAMPED != 0,
        })
    }
}

impl PageCodec for RowKey {
    type Wire = RowKey;

    fn wire(&self, _: &mut Outgoing<'_>) -> Result<RowKey, crate::Error> {
        Ok(*self)
    }

    fn unwire(wire: RowKey, _: &mut Incoming<'_>) -> Result<Self, crate::Error> {
        Ok(wire)
    }
}

/// The field tags, as the fingerprint's variants 0 and 1 name them.
const INLINE: u8 = 0;
const SPILLED: u8 = 1;

/// One field as a page or a log record holds it: its value, or the
/// reference of a spilled one. A value has one image: an inline field long
/// enough to spill and a reference no spilled field could have are refused
/// in both directions, so decoding and encoding again returns the bytes.
pub(crate) struct StoredValueWire(pub(crate) StoredValue);

fn non_canonical(reason: &'static str) -> Error {
    Error::NonCanonical { reason }
}

impl WorthBinaryValue for StoredValueWire {
    const FINGERPRINT: TypeFingerprint =
        TypeFingerprint::__derived_new("worth.relational.stored_value", 1)
            .__derived_variant(0, "inline")
            .__derived_field("value", Value::FINGERPRINT)
            .__derived_variant(1, "spilled")
            .__derived_field("kind", u8::FINGERPRINT)
            .__derived_field("blob", BlobRef::FINGERPRINT);
    const MIN_WIRE_BYTES: usize = 1 + Value::MIN_WIRE_BYTES;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        match (self.0.spill(), self.0.inline()) {
            (Some(spill), _) => {
                out.write_tag_u8(SPILLED);
                out.write_tag_u8(match spill.kind() {
                    SpillKind::Bytes => 0,
                    SpillKind::Text => 1,
                });
                out.write(spill.blob())
            }
            (None, Some(value)) if stays_inline(value) => {
                out.write_tag_u8(INLINE);
                out.write(value)
            }
            (None, _) => Err(non_canonical("an inline field is long enough to spill")),
        }
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, Error> {
        match input.read_tag_u8()? {
            INLINE => {
                let stored = StoredValue::inline_only(input.read()?)
                    .ok_or(non_canonical("an inline field is long enough to spill"))?;
                Ok(Self(stored))
            }
            SPILLED => {
                let kind = match input.read_tag_u8()? {
                    0 => SpillKind::Bytes,
                    1 => SpillKind::Text,
                    _ => return Err(Error::OutOfRange { what: "spill kind" }),
                };
                let spill = SpillRef::admitted(kind, input.read()?)
                    .ok_or(non_canonical("a spilled field no value has"))?;
                Ok(Self(StoredValue::cold(spill)))
            }
            _ => Err(Error::OutOfRange {
                what: "stored value tag",
            }),
        }
    }
}

/// A cell is its fields in order, each in its one stored image.
impl StoredValue {
    /// The field's canonical bytes: its wire image, a spilled field's
    /// being its reference whether or not its bytes are in memory.
    pub(crate) fn image(&self) -> Result<Vec<u8>, Error> {
        worth_value::encode_column(&StoredValueWire(self.clone())).map(|bytes| bytes.into_vec())
    }
}

impl WorthBinaryValue for StoredCell {
    const FINGERPRINT: TypeFingerprint = Vec::<StoredValueWire>::FINGERPRINT;
    const MIN_WIRE_BYTES: usize = Vec::<StoredValueWire>::MIN_WIRE_BYTES;

    // The list codec counts the fields against the decode budget.
    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        out.write(&self.slots().map(StoredValueWire).collect::<Vec<_>>())
    }

    // Fields decode straight into the cell, as the list encode writes:
    // an inline cell's values are collected once, as a list of values.
    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, Error> {
        let push = |fields: &mut CellFields, field: StoredValueWire| fields.push(field.0);
        input
            .read_list(CellFields::Inline, push)
            .map(CellFields::into_cell)
    }
}

/// The entry tags, as the fingerprint's variants 0 and 1 name them.
const CELL: u8 = 0;
const BUNDLE: u8 = 1;

/// A row tree entry on a page: one stamped cell, or an entity bundle's
/// newest stamp with its aspects, compact stamps and cells as three
/// parallel arrays.
pub enum RowWire {
    Cell(Stamp, StoredCell),
    Bundle(Stamp, Vec<u32>, Vec<u64>, Vec<StoredCell>),
}

impl WorthBinaryValue for RowWire {
    const FINGERPRINT: TypeFingerprint =
        TypeFingerprint::__derived_new("worth.relational.row_entry", 2)
            .__derived_variant(0, "cell")
            .__derived_field("stamp", Stamp::FINGERPRINT)
            .__derived_field("fields", StoredCell::FINGERPRINT)
            .__derived_variant(1, "bundle")
            .__derived_field("newest", Stamp::FINGERPRINT)
            .__derived_field("aspects", Vec::<u32>::FINGERPRINT)
            .__derived_field("stamps", Vec::<u64>::FINGERPRINT)
            .__derived_field("cells", Vec::<StoredCell>::FINGERPRINT);
    const MIN_WIRE_BYTES: usize = 1 + Stamp::MIN_WIRE_BYTES + 4;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        match self {
            Self::Cell(stamp, fields) => {
                out.write_tag_u8(CELL);
                out.write(stamp)?;
                out.write(fields)
            }
            Self::Bundle(newest, aspects, stamps, cells) => {
                out.write_tag_u8(BUNDLE);
                out.write(newest)?;
                out.write(aspects)?;
                out.write(stamps)?;
                out.write(cells)
            }
        }
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, Error> {
        match input.read_tag_u8()? {
            CELL => Ok(Self::Cell(input.read()?, input.read()?)),
            BUNDLE => Ok(Self::Bundle(
                input.read()?,
                input.read()?,
                input.read()?,
                input.read()?,
            )),
            _ => Err(Error::OutOfRange {
                what: "row entry tag",
            }),
        }
    }
}

impl PageCodec for RowVersion {
    type Wire = RowWire;

    fn wire(&self, _: &mut Outgoing<'_>) -> Result<RowWire, crate::Error> {
        Ok(match self {
            Self::Cell { stamp, cell } => RowWire::Cell(*stamp, cell.clone()),
            Self::Bundle(bundle) => RowWire::Bundle(
                bundle.newest(),
                bundle.aspects().iter().map(|aspect| aspect.get()).collect(),
                bundle.stamps().to_vec(),
                bundle.cells().to_vec(),
            ),
        })
    }

    fn unwire(wire: RowWire, _: &mut Incoming<'_>) -> Result<Self, crate::Error> {
        Ok(match wire {
            RowWire::Cell(stamp, cell) => Self::Cell { stamp, cell },
            RowWire::Bundle(newest, aspects, stamps, cells) => {
                let aspects = aspects.into_iter().map(SchemaAspectId::new).collect();
                let bundle = EntityBundle::new(
                    aspects,
                    stamps.into_boxed_slice(),
                    cells.into_boxed_slice(),
                    newest,
                )?;
                Self::Bundle(Arc::new(bundle))
            }
        })
    }
}

impl PageCodec for Vec<LoggedWrite> {
    type Wire = Vec<LoggedWrite>;

    fn wire(&self, _: &mut Outgoing<'_>) -> Result<Self::Wire, crate::Error> {
        Ok(self.clone())
    }

    fn unwire(mut wire: Self::Wire, incoming: &mut Incoming<'_>) -> Result<Self, crate::Error> {
        for write in &mut wire {
            write.warm(incoming.pages())?;
        }
        Ok(wire)
    }
}
