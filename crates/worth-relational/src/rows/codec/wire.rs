//! Canonical column encodings of keys, row versions and row writes, for the
//! WAL and for tree pages.

use std::sync::Arc;

use worth_id::{EntityId, SchemaAspectId, Stamp};
use worth_value::{ColumnReader, ColumnWriter, Error, TypeFingerprint, Value, WorthBinaryValue};

use super::super::bundle::EntityBundle;
use super::super::cell::{cell, Cell, Phase, RowVersion};
use super::super::key::{RowKey, Scope};
use crate::pages::{Incoming, Outgoing, PageCodec};

impl WorthBinaryValue for RowKey {
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::new("worth.relational.row_key", 1)
        .field("scope", u8::FINGERPRINT)
        .field("cluster", u64::FINGERPRINT)
        .field("entity", EntityId::FINGERPRINT)
        .field("aspect", u32::FINGERPRINT)
        .field("item", EntityId::FINGERPRINT);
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
/// On the wire it shares the byte saying whether fields follow, so every
/// delta logged without one keeps its bytes and its fingerprint, and a
/// signed archive of them still verifies.
#[derive(Clone, Debug, Eq, PartialEq)]
// v2-guard: plain-data
pub struct LoggedWrite {
    pub key: RowKey,
    pub after: Option<Cell>,
    pub phase: Phase,
    pub restamped: bool,
}

impl LoggedWrite {
    /// An authored (phase 0) write, as every home row write is.
    pub fn authored(key: RowKey, after: Option<Cell>) -> Self {
        Self {
            key,
            after,
            phase: 0,
            restamped: false,
        }
    }
}

/// The flag byte after a logged write's phase.
const FIELDS: u8 = 1;
const RESTAMPED: u8 = 2;

impl WorthBinaryValue for LoggedWrite {
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::new("worth.relational.logged_write", 2)
        .field("key", RowKey::FINGERPRINT)
        .field("phase", u16::FINGERPRINT)
        .field("after", Option::<Vec<Value>>::FINGERPRINT);
    const MIN_WIRE_BYTES: usize = RowKey::MIN_WIRE_BYTES + 2 + 1;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        out.write(&self.key)?;
        out.write(&self.phase)?;
        let fields = if self.after.is_some() { FIELDS } else { 0 };
        out.write_tag_u8(fields | if self.restamped { RESTAMPED } else { 0 });
        self.after
            .as_deref()
            .map_or(Ok(()), |after| out.write(&after.to_vec()))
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
            _ => Some(cell(input.read::<Vec<Value>>()?)),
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

/// The entry tags, as the fingerprint's variants 0 and 1 name them.
const CELL: u8 = 0;
const BUNDLE: u8 = 1;

/// A row tree entry on a page: one stamped cell, or an entity bundle's
/// newest stamp with its aspects, compact stamps and cells as three
/// parallel arrays.
pub enum RowWire {
    Cell(Stamp, Vec<Value>),
    Bundle(Stamp, Vec<u32>, Vec<u64>, Vec<Vec<Value>>),
}

impl WorthBinaryValue for RowWire {
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::new("worth.relational.row_entry", 1)
        .variant(0, "cell")
        .field("stamp", Stamp::FINGERPRINT)
        .field("fields", Vec::<Value>::FINGERPRINT)
        .variant(1, "bundle")
        .field("newest", Stamp::FINGERPRINT)
        .field("aspects", Vec::<u32>::FINGERPRINT)
        .field("stamps", Vec::<u64>::FINGERPRINT)
        .field("cells", Vec::<Vec<Value>>::FINGERPRINT);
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
            Self::Cell { stamp, cell } => RowWire::Cell(*stamp, cell.to_vec()),
            Self::Bundle(bundle) => RowWire::Bundle(
                bundle.newest(),
                bundle.aspects().iter().map(|aspect| aspect.get()).collect(),
                bundle.stamps().to_vec(),
                bundle.cells().iter().map(|cell| cell.to_vec()).collect(),
            ),
        })
    }

    fn unwire(wire: RowWire, _: &mut Incoming<'_>) -> Result<Self, crate::Error> {
        Ok(match wire {
            RowWire::Cell(stamp, fields) => Self::Cell {
                stamp,
                cell: cell(fields),
            },
            RowWire::Bundle(newest, aspects, stamps, cells) => {
                let aspects = aspects.into_iter().map(SchemaAspectId::new).collect();
                let cells = cells.into_iter().map(cell).collect();
                let bundle = EntityBundle::new(aspects, stamps.into_boxed_slice(), cells, newest)?;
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

    fn unwire(wire: Self::Wire, _: &mut Incoming<'_>) -> Result<Self, crate::Error> {
        Ok(wire)
    }
}
