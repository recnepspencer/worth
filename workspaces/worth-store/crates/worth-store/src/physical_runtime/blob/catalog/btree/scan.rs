use std::ops::Bound;

use worth_store_physical_format::{
    BTreeNodeCellV1, BTreeNodeKind, BTreeNodeV1, PersistedRecordIdentity,
};

use crate::physical_runtime::{
    artifact_family::RegisteredIndexShape,
    blob::catalog::{
        PhysicalIndexPrefix, PhysicalIndexRange, PhysicalIndexScanBudget, PhysicalLayoutDenial,
    },
    LayoutPhysicalAllocation,
};

use super::lookup::{decode_leaf_record, PhysicalBTreeIndex, PhysicalBTreeReadCounters};

const MAXIMUM_HEIGHT: u8 = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PhysicalBTreeRangeEntry {
    canonical_key: [u8; 24],
    selected_record: PersistedRecordIdentity,
}

impl PhysicalBTreeRangeEntry {
    pub const fn canonical_key(self) -> [u8; 24] {
        self.canonical_key
    }

    pub const fn selected_record(self) -> PersistedRecordIdentity {
        self.selected_record
    }
}

enum ScanFrame {
    Interior {
        node: BTreeNodeV1,
        next_child: usize,
    },
    Leaf {
        node: BTreeNodeV1,
        next_cell: usize,
    },
}

/// Streams one Store-selected B-tree through a bounded five-node path stack.
/// No sibling hint or whole-keyspace materialization becomes routing truth.
pub struct PhysicalBTreeRangeCursor<'index, 'access, 'runtime> {
    scan: BTreeScan<'index, 'access, 'runtime>,
    lower: [u8; 24],
    upper: Option<[u8; 24]>,
}

struct BTreeScan<'index, 'access, 'runtime> {
    index: &'index PhysicalBTreeIndex<'access, 'runtime>,
    budget: PhysicalIndexScanBudget,
    pending: Option<(PersistedRecordIdentity, Option<u8>, u8)>,
    stack: Vec<ScanFrame>,
    counters: PhysicalBTreeReadCounters,
    done: bool,
    _allocation: LayoutPhysicalAllocation<'runtime>,
}

#[derive(Clone, Copy)]
struct ScanBounds<'a> {
    lower: Bound<&'a [u8]>,
    upper: Option<&'a [u8]>,
}

impl ScanBounds<'_> {
    fn before_lower(self, key: &[u8]) -> bool {
        match self.lower {
            Bound::Included(lower) => key < lower,
            Bound::Excluded(lower) => key <= lower,
            Bound::Unbounded => false,
        }
    }

    fn beyond_upper(self, key: &[u8]) -> bool {
        self.upper.is_some_and(|upper| key >= upper)
    }
}

impl<'access, 'runtime> PhysicalBTreeIndex<'access, 'runtime> {
    #[allow(
        clippy::result_large_err,
        reason = "preserve the typed layout denial at recovery admission"
    )]
    pub(in crate::physical_runtime) fn recovery_scan(
        &self,
        maximum_pages: u64,
    ) -> Result<PhysicalBTreeRangeCursor<'_, 'access, 'runtime>, PhysicalLayoutDenial> {
        self.admit_scan(
            self.registered.family(),
            self.port.reader().store_identity(),
            [0; 24],
            None,
            PhysicalIndexScanBudget::recovery_pages(maximum_pages),
        )
    }

    pub fn range<'index>(
        &'index self,
        range: PhysicalIndexRange,
        budget: PhysicalIndexScanBudget,
    ) -> Result<PhysicalBTreeRangeCursor<'index, 'access, 'runtime>, PhysicalLayoutDenial> {
        self.damaged_node.set(None);
        self.registered
            .admit_shape(RegisteredIndexShape::Range)
            .map_err(|_| PhysicalLayoutDenial::ShapeNotAdmitted(self.registered.family()))?;
        self.admit_scan(
            range.family(),
            range.store(),
            range.lower(),
            range.upper(),
            budget,
        )
    }

    pub fn prefix<'index>(
        &'index self,
        prefix: PhysicalIndexPrefix,
        budget: PhysicalIndexScanBudget,
    ) -> Result<PhysicalBTreeRangeCursor<'index, 'access, 'runtime>, PhysicalLayoutDenial> {
        self.damaged_node.set(None);
        self.registered
            .admit_shape(RegisteredIndexShape::Prefix)
            .map_err(|_| PhysicalLayoutDenial::ShapeNotAdmitted(self.registered.family()))?;
        let (lower, upper) = prefix.bounds();
        self.admit_scan(prefix.family(), prefix.store(), lower, upper, budget)
    }

    fn admit_scan<'index>(
        &'index self,
        family: worth_store_physical_format::DurableArtifactFamilyId,
        store: worth_store_physical_format::store_namespace::StableStoreIdentity,
        lower: [u8; 24],
        upper: Option<[u8; 24]>,
        budget: PhysicalIndexScanBudget,
    ) -> Result<PhysicalBTreeRangeCursor<'index, 'access, 'runtime>, PhysicalLayoutDenial> {
        if family != self.registered.family() {
            return Err(PhysicalLayoutDenial::ShapeNotAdmitted(
                self.registered.family(),
            ));
        }
        if store != self.port.reader().store_identity() {
            return Err(PhysicalLayoutDenial::ForeignStore);
        }
        let allocation = self
            .port
            .admit_scan_stack()
            .map_err(PhysicalLayoutDenial::ScanScratchUnavailable)?;
        Ok(PhysicalBTreeRangeCursor {
            lower,
            upper,
            scan: BTreeScan {
                index: self,
                budget,
                pending: self.root.map(|root| (root, None, 0)),
                stack: Vec::with_capacity(MAXIMUM_HEIGHT as usize),
                counters: PhysicalBTreeReadCounters::default(),
                done: self.root.is_none(),
                _allocation: allocation,
            },
        })
    }
}

impl PhysicalBTreeRangeCursor<'_, '_, '_> {
    pub const fn counters(&self) -> PhysicalBTreeReadCounters {
        self.scan.counters
    }
}

impl BTreeScan<'_, '_, '_> {
    fn load_pending(&mut self, bounds: ScanBounds<'_>) -> Result<(), PhysicalLayoutDenial> {
        let Some((record, expected_level, depth)) = self.pending.take() else {
            return Ok(());
        };
        if depth >= MAXIMUM_HEIGHT {
            return Err(PhysicalLayoutDenial::TreeDepthExceeded);
        }
        if self.counters.page_touches() >= self.budget.maximum_pages() {
            return Err(PhysicalLayoutDenial::ScanBudgetExhausted);
        }
        let node = self.index.read_selected_node(record, &mut self.counters)?;
        if self.counters.page_touches() > self.budget.maximum_pages() {
            return Err(PhysicalLayoutDenial::ScanBudgetExhausted);
        }
        if expected_level.is_some_and(|level| node.level() != level) {
            return Err(PhysicalLayoutDenial::TreeTopologyDamaged);
        }
        match node.kind() {
            BTreeNodeKind::Interior => {
                let next_child = node.cells().partition_point(|cell| {
                    self.counters.observe_comparison();
                    match bounds.lower {
                        Bound::Included(lower) | Bound::Excluded(lower) => cell.key() <= lower,
                        Bound::Unbounded => false,
                    }
                });
                self.stack.push(ScanFrame::Interior { node, next_child });
            }
            BTreeNodeKind::Leaf => {
                let next_cell = node.cells().partition_point(|cell| {
                    self.counters.observe_comparison();
                    bounds.before_lower(cell.key())
                });
                self.stack.push(ScanFrame::Leaf { node, next_cell });
            }
        }
        Ok(())
    }

    fn advance(
        &mut self,
        bounds: ScanBounds<'_>,
    ) -> Result<Option<&BTreeNodeCellV1>, PhysicalLayoutDenial> {
        let Some(cell) = self.advance_leaf(bounds)? else {
            return Ok(None);
        };
        let Some(ScanFrame::Leaf { node, .. }) = self.stack.last() else {
            unreachable!("selected scan leaf is held on the path")
        };
        Ok(node.cells().get(cell))
    }

    fn advance_leaf(
        &mut self,
        bounds: ScanBounds<'_>,
    ) -> Result<Option<usize>, PhysicalLayoutDenial> {
        loop {
            if self.pending.is_some() {
                self.load_pending(bounds)?;
                continue;
            }
            let next_depth = self.stack.len() as u8;
            let Some(frame) = self.stack.last_mut() else {
                self.done = true;
                return Ok(None);
            };
            match frame {
                ScanFrame::Leaf { node, next_cell } => {
                    let Some(cell) = node.cells().get(*next_cell) else {
                        self.stack.pop();
                        continue;
                    };
                    *next_cell += 1;
                    self.counters.observe_comparison();
                    if bounds.beyond_upper(cell.key()) {
                        return Ok(None);
                    }
                    return Ok(Some(*next_cell - 1));
                }
                ScanFrame::Interior { node, next_child } => {
                    let position = *next_child;
                    if position > node.cells().len() {
                        self.stack.pop();
                        continue;
                    }
                    *next_child += 1;
                    if position > 0 {
                        self.counters.observe_comparison();
                        if bounds.beyond_upper(node.cells()[position - 1].key()) {
                            self.stack.pop();
                            continue;
                        }
                    }
                    let child = if position == 0 {
                        node.first_child()
                    } else {
                        node.cells()[position - 1].child()
                    }
                    .ok_or(PhysicalLayoutDenial::TreeTopologyDamaged)?;
                    self.pending = Some((child, Some(node.level() - 1), next_depth));
                }
            }
        }
    }
}

impl Iterator for PhysicalBTreeRangeCursor<'_, '_, '_> {
    type Item = Result<PhysicalBTreeRangeEntry, PhysicalLayoutDenial>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.scan.done {
            return None;
        }
        let bounds = ScanBounds {
            lower: Bound::Included(&self.lower),
            upper: self.upper.as_ref().map(|upper| upper.as_slice()),
        };
        let result = match self.scan.advance(bounds) {
            Ok(Some(cell)) => range_entry(cell).map(Some),
            Ok(None) => Ok(None),
            Err(denial) => Err(denial),
        };
        match result {
            Ok(Some(entry)) => Some(Ok(entry)),
            Ok(None) => {
                self.scan.done = true;
                None
            }
            Err(denial) => {
                self.scan.done = true;
                Some(Err(denial))
            }
        }
    }
}

fn range_entry(cell: &BTreeNodeCellV1) -> Result<PhysicalBTreeRangeEntry, PhysicalLayoutDenial> {
    let canonical_key = cell
        .key()
        .try_into()
        .map_err(|_| PhysicalLayoutDenial::TreeTopologyDamaged)?;
    let selected_record = decode_leaf_record(
        cell.leaf_value()
            .ok_or(PhysicalLayoutDenial::MalformedLeafValue)?,
    )?;
    Ok(PhysicalBTreeRangeEntry {
        canonical_key,
        selected_record,
    })
}
