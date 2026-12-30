//! Paged reverse-edge store implementing [`worth_signal::EdgeStore`] over
//! `worth-ptree` trees. Each branch head keeps one paged store for point and
//! range readers, index-region readers, and produced-key owners.
use std::collections::BTreeSet;

use worth_id::EntityId;
use worth_ptree::{
    Count, Edit, Interval, IntervalEdit, IntervalIndex, IntervalSummary, PTree, RegionCover,
    RegionEdit, RegionIndex, RegionLaw,
};
use worth_signal::{EdgeDelta, EdgeStore};

use super::delta::Replacement;
use super::edge_deltas::deltas_for_replacements;
use super::state::Target;
use crate::pages::{
    put_tree, take_tree, Incoming, Outgoing, PageCodec, PagedTreeStore, Pages, TreeWire,
};
use crate::regions::{RowCrossing, RowRegion, RowRegions};
use crate::rows::RowKey;
use crate::Error;

/// Up to 64 declaration numbers on the same `(entity, child)` sharing
/// identical interval bounds pack into one bitset entry.
#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
struct Readers {
    entity: EntityId,
    child: EntityId,
    base: u32,
    bits: u64,
}

impl Readers {
    fn append(self, each: &mut dyn FnMut(Target)) {
        let mut bits = self.bits;
        while bits != 0 {
            each(Target::child(
                self.base | bits.trailing_zeros(),
                self.entity,
                self.child,
            ));
            bits &= bits - 1;
        }
    }
}

impl PageCodec for Readers {
    type Wire = ((EntityId, EntityId), (u32, u64));

    fn wire(&self, _: &mut Outgoing<'_>) -> Result<Self::Wire, Error> {
        Ok(((self.entity, self.child), (self.base, self.bits)))
    }
    fn unwire(
        ((entity, child), (base, bits)): Self::Wire,
        _: &mut Incoming<'_>,
    ) -> Result<Self, Error> {
        if !base.is_multiple_of(64) || bits == 0 {
            return Err(Error::Corrupt("invalid derived reader block"));
        }
        Ok(Self {
            entity,
            child,
            base,
            bits,
        })
    }
}

type RangeChange<'a> = (&'a RowKey, EntityId, EntityId, u32, u64, Option<&'a RowKey>);
type Reverse = IntervalIndex<
    RowKey,
    Readers,
    PagedTreeStore<(RowKey, Readers), RowKey, IntervalSummary<RowKey>>,
>;
type RegionId = (Target, u64);
type RegionKey = (<RowRegions as RegionLaw>::Place, RegionId);
type RegionStore = PagedTreeStore<RegionKey, RowRegion, RegionCover<RowRegions>>;
type Regions = RegionIndex<RowRegions, RegionId, RegionStore>;
type Owners = PTree<RowKey, Target, Count, PagedTreeStore<RowKey, Target, Count>>;

pub(super) type EdgeStoreWire = (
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

/// Paged reverse edges for one branch head, shared across forks in O(1).
#[derive(Clone)]
pub(crate) struct PagedEdgeStore {
    reverse: Reverse,
    pub(super) regions: Regions,
    pub(super) owners: Owners,
}

impl EdgeStore<RowKey, RowRegions> for PagedEdgeStore {
    type Reader = Target;
    type Error = Error;

    fn readers_of_row(&self, key: &RowKey, each: &mut dyn FnMut(Target)) -> Result<(), Error> {
        self.reverse
            .stab(key, |readers, _, _| readers.append(each))?;
        Ok(())
    }

    fn readers_of_region(
        &self,
        crossing: &RowCrossing,
        each: &mut dyn FnMut(Target),
    ) -> Result<(), Error> {
        if self.regions.is_empty() {
            return Ok(());
        }
        self.regions
            .crossed(crossing, |(target, _), _| each(*target))?;
        Ok(())
    }

    fn apply_edge_deltas(
        &mut self,
        deltas: &[EdgeDelta<RowKey, Target, RowRegions>],
    ) -> Result<(), Error> {
        if deltas.is_empty() {
            return Ok(());
        }
        let (mut region_edits, mut owner_edits, mut range_changes) =
            (Vec::new(), Vec::new(), Vec::new());
        for delta in deltas {
            match delta {
                EdgeDelta::PutRegion {
                    reader,
                    ordinal,
                    region,
                } => region_edits.push(RegionEdit::Put((*reader, *ordinal), region.clone())),
                EdgeDelta::RemoveRegion {
                    reader,
                    ordinal,
                    region,
                } => region_edits.push(RegionEdit::Remove((*reader, *ordinal), region.clone())),
                EdgeDelta::PutProducer { key, producer } => {
                    owner_edits.push(Edit::Put(*key, *producer))
                }
                EdgeDelta::RemoveProducer { key } => owner_edits.push(Edit::Remove(*key)),
                EdgeDelta::PutRange {
                    reader: Target(d, e, c),
                    low,
                    high,
                } => range_changes.push((low, *e, *c, d & !63, 1u64 << (d % 64), Some(high))),
                EdgeDelta::RemoveRange {
                    reader: Target(d, e, c),
                    low,
                    ..
                } => range_changes.push((low, *e, *c, d & !63, 1u64 << (d % 64), None)),
            }
        }
        if !region_edits.is_empty() {
            self.regions = self.regions.edit_batch(region_edits)?;
        }
        if !range_changes.is_empty() {
            self.apply_range_changes(range_changes)?;
        }
        if !owner_edits.is_empty() {
            self.owners = self.owners.edit_batch(owner_edits)?;
        }
        Ok(())
    }
}

impl PagedEdgeStore {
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

    pub(super) fn wire(&self, out: &mut Outgoing<'_>) -> Result<EdgeStoreWire, Error> {
        Ok((
            put_tree(self.reverse.tree(), out)?,
            put_tree(&self.owners, out)?,
            put_tree(self.regions.tree(), out)?,
        ))
    }

    pub(super) fn take(
        (reverse, owners, regions): EdgeStoreWire,
        input: &mut Incoming<'_>,
    ) -> Result<Self, Error> {
        Ok(Self {
            reverse: IntervalIndex::from_tree(take_tree(reverse, input)?),
            owners: take_tree(owners, input)?,
            regions: RegionIndex::from_tree(take_tree(regions, input)?),
        })
    }

    pub(super) fn apply_replacements(
        &mut self,
        changes: &[Replacement],
        forward: bool,
    ) -> Result<(), Error> {
        let deltas = deltas_for_replacements(changes, forward)?;
        self.apply_edge_deltas(&deltas)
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

    fn apply_range_changes(&mut self, mut reads: Vec<RangeChange<'_>>) -> Result<(), Error> {
        reads.sort_unstable();
        let mut edits = Vec::new();
        let mut next = Vec::new();
        // Blocks are disjoint. Flushing earlier blocks cannot introduce
        // siblings for a later one outside the original index bounds.
        let bounds = self.reverse.tree().summary();
        for block in reads.chunk_by(|a, b| (a.0, a.1, a.2, a.3) == (b.0, b.1, b.2, b.3)) {
            self.replace_block(block, &bounds, &mut next, &mut edits)?;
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
        block: &[RangeChange<'_>],
        bounds: &IntervalSummary<RowKey>,
        next: &mut Vec<(RowKey, u64)>,
        edits: &mut Vec<IntervalEdit<RowKey, Readers>>,
    ) -> Result<(), Error> {
        let Some(&(low, entity, child, base, _, _)) = block.first() else {
            return Ok(());
        };
        let key = |bits| Readers {
            entity,
            child,
            base,
            bits,
        };
        next.clear();
        let mut changed = 0;
        for &(_, _, _, _, bit, high) in block {
            changed |= bit;
            if let Some(high) = high {
                next.push((*high, bit));
            }
        }
        if bounds.lowest().is_some_and(|first| first <= low)
            && bounds.highest().is_some_and(|last| last >= low)
        {
            self.reverse.tree().visit(
                (*low, key(0))..=(*low, key(u64::MAX)),
                |_| true,
                |(_, readers), high| {
                    edits.push(IntervalEdit::Remove(*readers, *low));
                    next.push((*high, readers.bits & !changed));
                },
            )?;
        }
        // Usually a single point. Coalesce siblings with the same high
        // endpoint in one scratch buffer shared by all blocks.
        next.sort_unstable();
        for group in next.chunk_by(|a, b| a.0 == b.0) {
            let Some(&(high, _)) = group.first() else {
                continue;
            };
            let bits = group.iter().fold(0, |set, (_, mask)| set | mask);
            if bits != 0 {
                edits.push(IntervalEdit::Put(key(bits), Interval::new(*low, high)?));
            }
        }
        Ok(())
    }
}
