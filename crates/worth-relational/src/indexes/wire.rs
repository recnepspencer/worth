//! A head's indexes as a commit's page records them: each slot's tree root.

use std::sync::Arc;

use worth_authz::FieldPolicy;
use worth_id::usize_to_u64;
use worth_ptree::SpatialIndex;
use worth_value::{
    ColumnReader, ColumnWriter, Error as ValueError, TypeFingerprint, WorthBinaryValue,
};

use super::interval::IntervalSlot;
use super::multikey::MultikeySlot;
use super::ordered::OrderedIndex;
use super::spatial::GridIndex;
use super::text::TextIndex;
use super::ReductionSlot;
use super::{EmptySlots, IndexSet, IndexSlot};
use crate::pages::{put_tree, take_tree, Incoming, Outgoing, TreeWire};
use crate::Error;

type BoxWire = (u64, Option<([i64; 3], [i64; 3])>);
type IntervalWire = (u64, (Option<Vec<u8>>, Option<Vec<u8>>));

/// One index slot's root.
pub(crate) enum SlotWire {
    Reduction([u8; 32], (TreeWire<Vec<u8>>, TreeWire<Vec<u8>>)),
    Ordered(TreeWire<u64>),
    Spatial(TreeWire<BoxWire>),
    // A directory of grids inside the slot, one for each partition.
    Grids(TreeWire<u64>),
    /// The corpus's four root pages are the slot's links, in order, for
    /// each bit of `roots` set.
    Text {
        field: u64,
        sensitive: bool,
        roots: u8,
    },
    Interval(TreeWire<IntervalWire>),
    /// Posting, document-number and entity roots in link order.
    Multikey([TreeWire<u64>; 3]),
}

// The slot payloads still hold the same tree summaries. Version only the
// two spatial variants: tags 1 and 7 led to single-word Morton keys and
// must be refused before a cold grid can be queried or edited.
const SPATIAL: u8 = 8;
const GRIDS: u8 = 9;
// A second root has the same tree wire type. Version just this slot,
// leaving the manifest and all single-root reductions byte-identical.
const TIMED: u8 = 10;

impl WorthBinaryValue for SlotWire {
    const FINGERPRINT: TypeFingerprint =
        TypeFingerprint::__derived_new("worth.relational.index_slot", 4)
            .__derived_field("group_binding", <[u8; 32]>::FINGERPRINT)
            .__derived_field("group_root", TreeWire::<Vec<u8>>::FINGERPRINT)
            .__derived_field("ordered", TreeWire::<u64>::FINGERPRINT)
            .__derived_field("spatial", TreeWire::<BoxWire>::FINGERPRINT)
            .__derived_field("text_field", u64::FINGERPRINT)
            .__derived_field("text_sensitive", bool::FINGERPRINT)
            .__derived_field("text_roots", u8::FINGERPRINT)
            .__derived_field("interval", TreeWire::<IntervalWire>::FINGERPRINT)
            .__derived_field("multikey_postings", TreeWire::<u64>::FINGERPRINT)
            .__derived_field("multikey_numbers", TreeWire::<u64>::FINGERPRINT)
            .__derived_field("multikey_entities", TreeWire::<u64>::FINGERPRINT);
    const MIN_WIRE_BYTES: usize = 2;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), ValueError> {
        fn root<T: WorthBinaryValue>(
            out: &mut ColumnWriter,
            tag: u8,
            tree: &T,
        ) -> Result<(), ValueError> {
            out.write_tag_u8(tag);
            out.write(tree)
        }
        match self {
            Self::Grids(tree) => root(out, GRIDS, tree),
            Self::Reduction(binding, (scalar, deadlines)) => {
                out.write_tag_u8(if deadlines.is_some() { TIMED } else { 6 });
                out.write(binding)?;
                out.write(scalar)?;
                if let Some(tree) = deadlines {
                    out.write(tree)?;
                }
                Ok(())
            }
            Self::Ordered(tree) => root(out, 0, tree),
            Self::Spatial(tree) => root(out, SPATIAL, tree),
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
            Self::Interval(tree) => root(out, 4, tree),
            Self::Multikey(roots) => {
                out.write_tag_u8(5);
                roots.iter().try_for_each(|tree| out.write(tree))
            }
        }
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, ValueError> {
        Ok(match input.read_tag_u8()? {
            GRIDS => Self::Grids(input.read()?),
            6 => Self::Reduction(input.read()?, (input.read()?, None)),
            TIMED => Self::Reduction(input.read()?, (input.read()?, Some(input.read()?))),
            0 => Self::Ordered(input.read()?),
            SPATIAL => Self::Spatial(input.read()?),
            2 => Self::Text {
                field: input.read()?,
                sensitive: input.read()?,
                roots: input.read()?,
            },
            4 => Self::Interval(input.read()?),
            5 => Self::Multikey([input.read()?, input.read()?, input.read()?]),
            _ => {
                return Err(ValueError::OutOfRange {
                    what: "index slot tag",
                })
            }
        })
    }
}

use crate::pages::PageCodec;

impl PageCodec for GridIndex {
    type Wire = TreeWire<BoxWire>;
    fn wire(&self, out: &mut Outgoing<'_>) -> Result<Self::Wire, Error> {
        put_tree(self.0.tree(), out)
    }
    fn unwire(root: Self::Wire, incoming: &mut Incoming<'_>) -> Result<Self, Error> {
        Ok(Self(SpatialIndex::from_tree(take_tree(root, incoming)?)))
    }
}

impl PageCodec for IndexSlot {
    type Wire = SlotWire;
    fn wire(&self, out: &mut Outgoing<'_>) -> Result<SlotWire, Error> {
        Ok(match self {
            IndexSlot::Reduction(index) => SlotWire::Reduction(index.binding, index.wire(out)?),
            IndexSlot::Ordered(index) => SlotWire::Ordered(put_tree(&index.0, out)?),
            IndexSlot::Spatial(index) => SlotWire::Spatial(index.wire(out)?),
            IndexSlot::Grids(grids) => SlotWire::Grids(put_tree(grids, out)?),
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
            IndexSlot::Interval(index) => SlotWire::Interval(put_tree(index.0.tree(), out)?),
            IndexSlot::Multikey(index) => SlotWire::Multikey([
                put_tree(index.postings.tree(), out)?,
                put_tree(&index.numbers, out)?,
                put_tree(&index.entities, out)?,
            ]),
        })
    }
    fn unwire(slot: SlotWire, incoming: &mut Incoming<'_>) -> Result<Self, Error> {
        Self::decode(slot, incoming, &mut EmptySlots::default())
    }
}

impl IndexSlot {
    fn decode(
        slot: SlotWire,
        incoming: &mut Incoming<'_>,
        empty: &mut EmptySlots,
    ) -> Result<Self, Error> {
        let home = incoming.pages();
        Ok(match slot {
            SlotWire::Ordered(None) => empty.ordered(home),
            SlotWire::Spatial(None) => empty.spatial(home),
            SlotWire::Interval(None) => empty.interval(home),
            SlotWire::Multikey([None, None, None]) => empty.multikey(home),
            SlotWire::Reduction(binding, root) => {
                let mut links = Vec::new();
                for tree in [&root.0, &root.1] {
                    if tree.is_some() {
                        links.push(incoming.link()?);
                    }
                }
                IndexSlot::Reduction(Arc::new(ReductionSlot::new(binding, root, links)))
            }
            SlotWire::Ordered(root) => {
                IndexSlot::Ordered(Arc::new(OrderedIndex(take_tree(root, incoming)?)))
            }
            SlotWire::Spatial(root) => {
                IndexSlot::Spatial(Arc::new(GridIndex::unwire(root, incoming)?))
            }
            SlotWire::Grids(root) => IndexSlot::Grids(Arc::new(take_tree(root, incoming)?)),
            SlotWire::Text {
                field,
                sensitive,
                roots,
            } => {
                let field = usize::try_from(field).map_err(|_| Error::Corrupt("text field"))?;
                let policy = if sensitive {
                    FieldPolicy::Sensitive
                } else {
                    FieldPolicy::Open
                };
                if roots == 0 {
                    return empty.text(home, field, policy);
                }
                if roots & !0x0f != 0 {
                    return Err(Error::Corrupt("text root mask"));
                }
                let mut pages = [None; 4];
                for (bit, page) in pages.iter_mut().enumerate() {
                    if roots & (1 << bit) != 0 {
                        *page = Some(incoming.link()?);
                    }
                }

                IndexSlot::Text(Arc::new(TextIndex::reopened(field, policy, home, pages)?))
            }
            SlotWire::Interval(root) => IndexSlot::Interval(Arc::new(IntervalSlot(
                worth_ptree::IntervalIndex::from_tree(take_tree(root, incoming)?),
            ))),
            SlotWire::Multikey([postings, numbers, entities]) => {
                IndexSlot::Multikey(Arc::new(MultikeySlot {
                    postings: worth_ptree::Postings::from_tree(take_tree(postings, incoming)?),
                    numbers: take_tree(numbers, incoming)?,
                    entities: take_tree(entities, incoming)?,
                }))
            }
        })
    }
}

impl IndexSet {
    pub(crate) fn wire(
        &self,
        out: &mut Outgoing<'_>,
    ) -> Result<(Vec<SlotWire>, TreeWire<u64>), Error> {
        let slots = (0..self.slots.len())
            .map(|at| {
                self.slots
                    .get(at)
                    .ok_or(Error::Corrupt("index slot count"))?
                    .wire(out)
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok((slots, put_tree(&self.partitions, out)?))
    }
    pub(crate) fn unwire(
        (wire, partitions): (Vec<SlotWire>, TreeWire<u64>),
        incoming: &mut Incoming<'_>,
    ) -> Result<Self, Error> {
        let mut empty = EmptySlots::default();
        let slots = wire
            .into_iter()
            .map(|slot| IndexSlot::decode(slot, incoming, &mut empty))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self {
            checked: Arc::default(),
            slots: super::slots::Slots::new(slots),
            partitions: take_tree(partitions, incoming)?,
            pages: incoming.pages().clone(),
        })
    }
}
