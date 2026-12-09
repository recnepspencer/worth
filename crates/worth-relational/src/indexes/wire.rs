//! A head's indexes as a commit's page records them: each slot's tree root.

use std::sync::Arc;

use worth_authz::FieldPolicy;
use worth_ptree::SpatialIndex;
use worth_value::{
    ColumnReader, ColumnWriter, Error as ValueError, TypeFingerprint, WorthBinaryValue,
};

use super::arena::DenseArena;
use super::ordered::OrderedIndex;
use super::spatial::GridIndex;
use super::text::TextIndex;
use super::{IndexSet, IndexSlot};
use crate::pages::{put_tree, take_tree, Incoming, Outgoing, TreeWire};
use crate::Error;

type BoxWire = (u64, Option<([i64; 3], [i64; 3])>);

/// One index slot's root.
pub(crate) enum SlotWire {
    Ordered(TreeWire<u64>),
    Spatial(TreeWire<BoxWire>),
    Text {
        field: u64,
        sensitive: bool,
        documents: TreeWire<u64>,
    },
    Arena(TreeWire<u64>),
}

impl WorthBinaryValue for SlotWire {
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::new("worth.relational.index_slot", 1)
        .field("ordered", TreeWire::<u64>::FINGERPRINT)
        .field("spatial", TreeWire::<BoxWire>::FINGERPRINT)
        .field("text_field", u64::FINGERPRINT)
        .field("text_sensitive", bool::FINGERPRINT);
    const MIN_WIRE_BYTES: usize = 2;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), ValueError> {
        match self {
            Self::Ordered(root) => {
                out.write_tag_u8(0);
                out.write(root)
            }
            Self::Spatial(root) => {
                out.write_tag_u8(1);
                out.write(root)
            }
            Self::Text {
                field,
                sensitive,
                documents,
            } => {
                out.write_tag_u8(2);
                out.write(field)?;
                out.write(sensitive)?;
                out.write(documents)
            }
            Self::Arena(root) => {
                out.write_tag_u8(3);
                out.write(root)
            }
        }
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, ValueError> {
        Ok(match input.read_tag_u8()? {
            0 => Self::Ordered(input.read()?),
            1 => Self::Spatial(input.read()?),
            2 => Self::Text {
                field: input.read()?,
                sensitive: input.read()?,
                documents: input.read()?,
            },
            3 => Self::Arena(input.read()?),
            _ => {
                return Err(ValueError::OutOfRange {
                    what: "index slot tag",
                })
            }
        })
    }
}

impl IndexSet {
    /// Persists every slot's resident nodes and records its root.
    pub(crate) fn wire(&self, out: &mut Outgoing<'_>) -> Result<Vec<SlotWire>, Error> {
        self.slots
            .iter()
            .map(|slot| {
                Ok(match slot {
                    IndexSlot::Ordered(index) => SlotWire::Ordered(put_tree(&index.0, out)?),
                    IndexSlot::Spatial(index) => SlotWire::Spatial(put_tree(index.0.tree(), out)?),
                    IndexSlot::Text(index) => SlotWire::Text {
                        field: index.field as u64,
                        sensitive: index.policy == FieldPolicy::Sensitive,
                        documents: put_tree(&index.documents, out)?,
                    },
                    IndexSlot::Arena(index) => SlotWire::Arena(put_tree(&index.0, out)?),
                })
            })
            .collect()
    }

    /// The indexes [`IndexSet::wire`] recorded, opened on their cold roots.
    pub(crate) fn unwire(wire: Vec<SlotWire>, incoming: &mut Incoming<'_>) -> Result<Self, Error> {
        let slots = wire
            .into_iter()
            .map(|slot| {
                Ok(match slot {
                    SlotWire::Ordered(root) => {
                        IndexSlot::Ordered(OrderedIndex(take_tree(root, incoming)?))
                    }
                    SlotWire::Spatial(root) => IndexSlot::Spatial(GridIndex(
                        SpatialIndex::from_tree(take_tree(root, incoming)?),
                    )),
                    SlotWire::Text {
                        field,
                        sensitive,
                        documents,
                    } => {
                        let field =
                            usize::try_from(field).map_err(|_| Error::Corrupt("text field"))?;
                        let policy = if sensitive {
                            FieldPolicy::Sensitive
                        } else {
                            FieldPolicy::Open
                        };
                        IndexSlot::Text(TextIndex::reopened(
                            field,
                            policy,
                            take_tree(documents, incoming)?,
                        ))
                    }
                    SlotWire::Arena(root) => {
                        IndexSlot::Arena(DenseArena(take_tree(root, incoming)?))
                    }
                })
            })
            .collect::<Result<_, Error>>()?;
        Ok(Self {
            slots: Arc::new(slots),
        })
    }
}
