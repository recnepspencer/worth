//! One interval per target and lower bound, including absent keys, empty scans
//! and rank gaps. Each index region a target read sits in its own index.
//! Output ownership also indexes producers a new read may demand.
use super::delta::{Entry, Replacement};
use super::parts::ColdParts;
use super::persist::Read;
use super::state::Target;
use crate::indexes::{RowRegion, RowRegions};
use crate::pages::{
    put_tree, take_tree, Incoming, Outgoing, PageCodec, PagedTreeStore, Pages, TreeWire,
};
use crate::rows::{RowKey, RowSpace};
use crate::schema::Schema;
use crate::Error;
use std::collections::{BTreeMap, BTreeSet};
use worth_id::EntityId;
use worth_ptree::{
    Count, Edit, Interval, IntervalEdit, IntervalIndex, IntervalSummary, PTree, RegionCover,
    RegionEdit, RegionIndex, RegionLaw,
};

/// Declarations on the same entity often observe the same placement
/// and inputs. Share an interval only for *identical* endpoints. A block
/// has at most 64 distinct highs even if every declaration diverges.
#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
struct Readers {
    entity: EntityId,
    base: u32,
    bits: u64,
}

impl Readers {
    fn append(self, into: &mut Vec<Target>) {
        let mut bits = self.bits;
        while bits != 0 {
            into.push((self.base | bits.trailing_zeros(), self.entity));
            bits &= bits - 1;
        }
    }
}

impl PageCodec for Readers {
    type Wire = (EntityId, (u32, u64));

    fn wire(&self, _: &mut Outgoing<'_>) -> Result<Self::Wire, Error> {
        Ok((self.entity, (self.base, self.bits)))
    }

    fn unwire((entity, (base, bits)): Self::Wire, _: &mut Incoming<'_>) -> Result<Self, Error> {
        if !base.is_multiple_of(64) || bits == 0 {
            return Err(Error::Corrupt("invalid derived reader block"));
        }
        Ok(Self { entity, base, bits })
    }
}

type Change<'a> = (&'a RowKey, EntityId, u32, u64, Option<&'a RowKey>);

type Reverse = IntervalIndex<
    RowKey,
    Readers,
    PagedTreeStore<(RowKey, Readers), RowKey, IntervalSummary<RowKey>>,
>;
/// A region by its reader and its position in that reader's one read list.
type RegionId = (Target, u64);
type RegionKey = (<RowRegions as RegionLaw>::Place, RegionId);
type RegionStore = PagedTreeStore<RegionKey, RowRegion, RegionCover<RowRegions>>;
type Regions = RegionIndex<RowRegions, RegionId, RegionStore>;
type Owners = PTree<RowKey, Target, Count, PagedTreeStore<RowKey, Target, Count>>;
pub(super) type PostingWire = (
    TreeWire<<IntervalSummary<RowKey> as PageCodec>::Wire>,
    TreeWire<u64>,
    TreeWire<<RegionCover<RowRegions> as PageCodec>::Wire>,
);

impl PageCodec for IntervalSummary<RowKey> {
    const PACK_OVERFLOW: bool = true;
    type Wire = (u64, (Option<RowKey>, Option<RowKey>));
    fn wire(&self, _: &mut Outgoing<'_>) -> Result<Self::Wire, Error> {
        Ok((
            self.count(),
            (self.lowest().copied(), self.highest().copied()),
        ))
    }
    fn unwire((count, (low, high)): Self::Wire, _: &mut Incoming<'_>) -> Result<Self, Error> {
        if low.is_none() || low > high {
            return Err(Error::Corrupt("derived posting bounds"));
        }
        Ok(Self::new(count, low, high))
    }
    fn validate_length(&self, len: usize) -> Result<(), Error> {
        if self.count() != worth_id::usize_to_u64(len) {
            return Err(Error::Corrupt("derived posting count"));
        }
        Ok(())
    }
}

#[derive(Clone)]
pub(super) struct Postings {
    reverse: Reverse,
    pub(super) regions: Regions,
    pub(super) owners: Owners,
}

impl Postings {
    pub(super) const REVERSE_FORMAT: worth_value::TypeFingerprint =
        PagedTreeStore::<(RowKey, Readers), RowKey, IntervalSummary<RowKey>>::NODE_FORMAT;
    pub(super) const REGION_FORMAT: worth_value::TypeFingerprint = RegionStore::NODE_FORMAT;
    pub(super) fn new(pages: &Pages) -> Self {
        Self {
            reverse: IntervalIndex::new(PagedTreeStore::over(pages)),
            regions: RegionIndex::new(PagedTreeStore::over(pages)),
            owners: PTree::new(PagedTreeStore::over(pages)),
        }
    }
    pub(super) fn wire(&self, out: &mut Outgoing<'_>) -> Result<PostingWire, Error> {
        Ok((
            put_tree(self.reverse.tree(), out)?,
            put_tree(&self.owners, out)?,
            put_tree(self.regions.tree(), out)?,
        ))
    }
    pub(super) fn take(
        (reverse, owners, regions): PostingWire,
        input: &mut Incoming<'_>,
    ) -> Result<Self, Error> {
        Ok(Self {
            reverse: IntervalIndex::from_tree(take_tree(reverse, input)?),
            owners: take_tree(owners, input)?,
            regions: RegionIndex::from_tree(take_tree(regions, input)?),
        })
    }
    pub(super) fn readers(&self, key: RowKey, pending: &mut Vec<Target>) -> Result<(), Error> {
        self.reverse
            .stab(&key, |readers, _, _| readers.append(pending))?;
        Ok(())
    }

    pub(super) fn edit(&mut self, changes: &[Replacement], forward: bool) -> Result<(), Error> {
        let mut outputs = Vec::new();
        let mut regions = Vec::new();
        // Release all old keys before inserting new ones (rank swaps).
        for insert in [false, true] {
            for (target, (before, after)) in changes {
                let (old, new) = if insert == forward {
                    (before, after)
                } else {
                    (after, before)
                };
                let Some((key, settled)) = new else { continue };
                if old.as_ref().is_none_or(|o| o.0 != *key) {
                    outputs.push(if insert {
                        Edit::Put(*key, *target)
                    } else {
                        Edit::Remove(*key)
                    });
                }
                for (i, read) in settled.reads.iter().enumerate() {
                    if let Read::Region { region } = read
                        && old.as_ref().and_then(|o| o.1.reads.get(i)) != Some(read)
                    {
                        let id = (*target, worth_id::usize_to_u64(i));
                        let region = RowRegion::clone(region);
                        regions.push(if insert {
                            RegionEdit::Put(id, region)
                        } else {
                            RegionEdit::Remove(id, region)
                        });
                    }
                }
            }
        }
        self.regions = self.regions.edit_batch(regions)?;
        self.edit_reads(changes, forward)?;
        self.owners = self.owners.edit_batch(outputs)?;
        Ok(())
    }

    fn edit_reads(&mut self, changes: &[Replacement], forward: bool) -> Result<(), Error> {
        let mut reads = Vec::new();
        for (target, (before, after)) in changes {
            let (old, new) = if forward {
                (before, after)
            } else {
                (after, before)
            };
            let (decl, entity) = *target;
            let base = decl & !63;
            let bit = 1u64 << (decl % 64);
            let prior = intervals(old)?;
            let next = intervals(new)?;
            for &(low, _) in &prior {
                if next.binary_search_by_key(&low, |pair| pair.0).is_err() {
                    reads.push((low, entity, base, bit, None));
                }
            }
            for (low, high) in next {
                if prior.binary_search(&(low, high)).is_err() {
                    reads.push((low, entity, base, bit, Some(high)));
                }
            }
        }
        // Sort borrowed bounds into tree order before expanding to owned
        // edits. This keeps the tree's merge scratch bounded even when a
        // single target records millions of reads.
        reads.sort_unstable();
        let mut edits = Vec::new();
        for block in reads.chunk_by(|a, b| (a.0, a.1, a.2) == (b.0, b.1, b.2)) {
            self.replace_block(block, &mut edits)?;
            if edits.len() >= 16 * 1024 {
                self.reverse = self.reverse.edit_batch(edits.drain(..))?;
            }
        }
        if !edits.is_empty() {
            self.reverse = self.reverse.edit_batch(edits)?;
        }
        Ok(())
    }

    /// Retain every sibling outside this edit, including when a single
    /// reader changes the high bound or leaves the interval altogether.
    fn replace_block(
        &self,
        block: &[Change<'_>],
        edits: &mut Vec<IntervalEdit<RowKey, Readers>>,
    ) -> Result<(), Error> {
        let Some(&(low, entity, base, _, _)) = block.first() else {
            return Ok(());
        };
        let key = |bits| Readers { entity, base, bits };
        let mut next = BTreeMap::new();
        let mut changed = 0;
        for &(_, _, _, bit, high) in block {
            changed |= bit;
            if let Some(high) = high {
                *next.entry(*high).or_default() |= bit;
            }
        }
        self.reverse.tree().visit(
            (*low, key(0))..=(*low, key(u64::MAX)),
            |_| true,
            |(_, readers), high| {
                edits.push(IntervalEdit::Remove(*readers, *low));
                *next.entry(*high).or_default() |= readers.bits & !changed;
            },
        )?;
        for (high, bits) in next {
            if bits != 0 {
                edits.push(IntervalEdit::Put(key(bits), Interval::new(*low, high)?));
            }
        }
        Ok(())
    }

    pub(super) fn demanded(
        &self,
        low: RowKey,
        high: RowKey,
        part: Option<RowKey>,
        into: &mut BTreeSet<Target>,
    ) -> Result<(), Error> {
        self.owners.visit(
            low..=high,
            |_| true,
            |key, target| {
                if part.is_none_or(|p| p.aspect() == key.aspect()) {
                    into.insert(*target);
                }
            },
        )?;
        Ok(())
    }
}

// For one reader, intervals with a common low have exactly the same
// union as the widest one. Only the forward record needs read order and
// multiplicity. Diff the unions so a removed maximum exposes its successor.
fn intervals(entry: &Option<Entry>) -> Result<Vec<(&RowKey, &RowKey)>, Error> {
    let Some((_, settled)) = entry else {
        return Ok(Vec::new());
    };
    let mut bounds: Vec<_> = settled.reads.iter().filter_map(interval).collect();
    // A wider valid interval must never mask an inverted one on replay.
    if bounds.iter().any(|(low, high)| low > high) {
        return Err(worth_ptree::Error::InvertedInterval.into());
    }
    bounds.sort_unstable();
    bounds.dedup_by(|later, earlier| {
        if earlier.0 != later.0 {
            return false;
        }
        earlier.1 = later.1;
        true
    });
    Ok(bounds)
}

fn interval(read: &Read) -> Option<(&RowKey, &RowKey)> {
    match read {
        Read::Row { key, .. } | Read::Output { row: key, .. } => Some((key, key)),
        Read::Range { low, high, .. } => Some((low, high)),
        Read::Region { .. } => None,
    }
}

// For tiny heads the target leaf itself is the complete posting list.
// Bound the inline representation independently of tree height.
pub(super) const INLINE: usize = 8;
impl ColdParts {
    pub(super) fn indexed(
        &self,
        schema: &Schema,
        rows: &RowSpace,
        pages: &Pages,
    ) -> Result<Postings, Error> {
        if let Some(index) = &self.postings {
            return Ok(index.clone());
        }
        if self.tree.len() > INLINE {
            return Err(Error::Corrupt("missing derived postings"));
        }
        let mut postings = Postings::new(pages);
        let mut edits = Vec::new();
        for (target, value) in self.entries()? {
            let part = value.ok_or(Error::Corrupt("unsettled checkpoint target"))?;
            let entry: Entry = (super::subset::output(schema, rows, target)?, part);
            edits.push((target, (None, Some(entry))));
        }
        postings.edit(&edits, true)?;
        Ok(postings)
    }
}
