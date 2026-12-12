//! A head's indexes as a commit's page records them: each slot's tree root.

use std::sync::Arc;

use worth_authz::FieldPolicy;
use worth_id::usize_to_u64;
use worth_ptree::SpatialIndex;
use worth_value::{
    ColumnReader, ColumnWriter, Error as ValueError, TypeFingerprint, WorthBinaryValue,
};

use super::arena::DenseArena;
use super::group::GroupSlot;
use super::interval::IntervalSlot;
use super::multikey::MultikeySlot;
use super::ordered::OrderedIndex;
use super::spatial::GridIndex;
use super::text::TextIndex;
use super::{IndexSet, IndexSlot};
use crate::pages::{put_tree, take_tree, Incoming, Outgoing, TreeWire};
use crate::Error;

type BoxWire = (u64, Option<([i64; 3], [i64; 3])>);
type IntervalWire = (u64, (Option<Vec<u8>>, Option<Vec<u8>>));

/// One index slot's root.
pub(crate) enum SlotWire {
    GroupSum([u8; 32], TreeWire<(u64, i128)>),
    Ordered(TreeWire<u64>),
    Spatial(TreeWire<BoxWire>),
    /// The corpus's four root pages are the slot's links, in order, for
    /// each bit of `roots` set.
    Text {
        field: u64,
        sensitive: bool,
        roots: u8,
    },
    Arena(TreeWire<u64>),
    Interval(TreeWire<IntervalWire>),
    Multikey {
        postings: TreeWire<u64>,
        numbers: TreeWire<u64>,
        entities: TreeWire<u64>,
    },
}

impl WorthBinaryValue for SlotWire {
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::new("worth.relational.index_slot", 3)
        .field("group_binding", <[u8; 32]>::FINGERPRINT)
        .field("group_root", TreeWire::<(u64, i128)>::FINGERPRINT)
        .field("ordered", TreeWire::<u64>::FINGERPRINT)
        .field("spatial", TreeWire::<BoxWire>::FINGERPRINT)
        .field("text_field", u64::FINGERPRINT)
        .field("text_sensitive", bool::FINGERPRINT)
        .field("text_roots", u8::FINGERPRINT)
        .field("interval", TreeWire::<IntervalWire>::FINGERPRINT)
        .field("multikey_postings", TreeWire::<u64>::FINGERPRINT)
        .field("multikey_numbers", TreeWire::<u64>::FINGERPRINT)
        .field("multikey_entities", TreeWire::<u64>::FINGERPRINT);
    const MIN_WIRE_BYTES: usize = 2;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), ValueError> {
        match self {
            Self::GroupSum(binding, root) => {
                out.write_tag_u8(6);
                out.write(binding)?;
                out.write(root)
            }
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
                roots,
            } => {
                out.write_tag_u8(2);
                out.write(field)?;
                out.write(sensitive)?;
                out.write(roots)
            }
            Self::Arena(root) => {
                out.write_tag_u8(3);
                out.write(root)
            }
            Self::Interval(root) => {
                out.write_tag_u8(4);
                out.write(root)
            }
            Self::Multikey {
                postings,
                numbers,
                entities,
            } => {
                out.write_tag_u8(5);
                out.write(postings)?;
                out.write(numbers)?;
                out.write(entities)
            }
        }
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, ValueError> {
        Ok(match input.read_tag_u8()? {
            6 => Self::GroupSum(input.read()?, input.read()?),
            0 => Self::Ordered(input.read()?),
            1 => Self::Spatial(input.read()?),
            2 => Self::Text {
                field: input.read()?,
                sensitive: input.read()?,
                roots: input.read()?,
            },
            3 => Self::Arena(input.read()?),
            4 => Self::Interval(input.read()?),
            5 => Self::Multikey {
                postings: input.read()?,
                numbers: input.read()?,
                entities: input.read()?,
            },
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
                    IndexSlot::GroupSum(index) => {
                        SlotWire::GroupSum(index.binding, put_tree(&index.tree, out)?)
                    }
                    IndexSlot::Ordered(index) => SlotWire::Ordered(put_tree(&index.0, out)?),
                    IndexSlot::Spatial(index) => SlotWire::Spatial(put_tree(index.0.tree(), out)?),
                    IndexSlot::Text(index) => {
                        let (_, pages) = index.flushed()?;
                        let mut roots = 0;
                        for (bit, page) in pages.iter().enumerate() {
                            if let Some(page) = page {
                                roots |= 1 << bit;
                                out.link(*page);
                            }
                        }
                        SlotWire::Text {
                            field: usize_to_u64(index.field),
                            sensitive: index.policy == FieldPolicy::Sensitive,
                            roots,
                        }
                    }
                    IndexSlot::Arena(index) => SlotWire::Arena(put_tree(&index.0, out)?),
                    IndexSlot::Interval(index) => {
                        SlotWire::Interval(put_tree(index.0.tree(), out)?)
                    }
                    IndexSlot::Multikey(index) => SlotWire::Multikey {
                        postings: put_tree(index.postings.tree(), out)?,
                        numbers: put_tree(&index.numbers, out)?,
                        entities: put_tree(&index.entities, out)?,
                    },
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
                    SlotWire::GroupSum(binding, root) => IndexSlot::GroupSum(GroupSlot {
                        binding,
                        tree: take_tree(root, incoming)?,
                    }),
                    SlotWire::Ordered(root) => {
                        IndexSlot::Ordered(OrderedIndex(take_tree(root, incoming)?))
                    }
                    SlotWire::Spatial(root) => IndexSlot::Spatial(GridIndex(
                        SpatialIndex::from_tree(take_tree(root, incoming)?),
                    )),
                    SlotWire::Text {
                        field,
                        sensitive,
                        roots,
                    } => {
                        let field =
                            usize::try_from(field).map_err(|_| Error::Corrupt("text field"))?;
                        let policy = if sensitive {
                            FieldPolicy::Sensitive
                        } else {
                            FieldPolicy::Open
                        };
                        if roots & !0x0f != 0 {
                            return Err(Error::Corrupt("text root mask"));
                        }
                        let mut pages = [None; 4];
                        for (bit, page) in pages.iter_mut().enumerate() {
                            if roots & (1 << bit) != 0 {
                                *page = Some(incoming.link()?);
                            }
                        }
                        let home = incoming.pages();
                        IndexSlot::Text(TextIndex::reopened(field, policy, home, pages)?)
                    }
                    SlotWire::Arena(root) => {
                        IndexSlot::Arena(DenseArena(take_tree(root, incoming)?))
                    }
                    SlotWire::Interval(root) => IndexSlot::Interval(IntervalSlot(
                        worth_ptree::IntervalIndex::from_tree(take_tree(root, incoming)?),
                    )),
                    SlotWire::Multikey {
                        postings,
                        numbers,
                        entities,
                    } => IndexSlot::Multikey(MultikeySlot {
                        postings: worth_ptree::Postings::from_tree(take_tree(postings, incoming)?),
                        numbers: take_tree(numbers, incoming)?,
                        entities: take_tree(entities, incoming)?,
                    }),
                })
            })
            .collect::<Result<_, Error>>()?;
        Ok(Self {
            slots: Arc::new(slots),
            pages: incoming.pages().clone(),
        })
    }
}
