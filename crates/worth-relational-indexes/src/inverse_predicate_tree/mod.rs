//! One funded mutable record set, addressed by genuine immutable registration slots.
mod balance;
mod removal;
#[cfg(test)]
mod tests;
use std::{cmp::Ordering, collections::BTreeMap};
use worth_execution::{ExecutionMemoryReservation, ExecutionRequest, WorkCeilingDenial};

/// Fixed-width, allocation-free enclosure algebra for requestless watch release.
/// Implementations must use bounded operations and must not consult Probe or
/// Source loans, reenter the SDK, do I/O, or panic.
pub trait PredicateSummary: Clone + Eq + Send + Sync + 'static {
    fn merge(own: &Self, children: [Option<&Self>; 2]) -> Self;
}

impl PredicateSummary for () {
    fn merge(_: &Self, _: [Option<&Self>; 2]) {}
}

#[derive(Debug)]
pub enum InversePredicateTreeDenial {
    CapacityOverflow,
    DuplicateSlot,
    Request(WorkCeilingDenial),
}

struct Record<Id, P, R, S> {
    pub probe: P,
    pub receiver: R,
    own: S,
    aggregate: S,
    parent: Option<Id>,
    children: [Option<Id>; 2],
    extrema: [Id; 2],
    height: u8,
    // Probe/receiver fields and actual tree backing close before this grant.
    _memory: Option<ExecutionMemoryReservation>,
}

pub struct InversePredicateTree<Id: Copy + Ord, P, R, S> {
    root: Option<Id>,
    records: BTreeMap<Id, Record<Id, P, R, S>>,
}
impl<Id: Copy + Ord, P, R, S> Default for InversePredicateTree<Id, P, R, S> {
    fn default() -> Self {
        Self {
            root: None,
            records: BTreeMap::new(),
        }
    }
}
impl<Id: Copy + Ord, P, R, S> Drop for InversePredicateTree<Id, P, R, S> {
    fn drop(&mut self) {
        while let Some((_, record)) = self.records.pop_first() {
            if self.records.is_empty() {
                drop(std::mem::take(&mut self.records));
            }
            drop(record);
        }
    }
}

/// Backing (including an empty last map) closes before its last original grant.
pub struct RetiredPredicate<Id, P, R, S> {
    empty_backing_custody: Option<BTreeMap<Id, Record<Id, P, R, S>>>,
    record_custody: Option<Record<Id, P, R, S>>,
}
impl<Id, P, R, S> Drop for RetiredPredicate<Id, P, R, S> {
    fn drop(&mut self) {
        drop(self.empty_backing_custody.take());
        // The actual probe/receiver and original grant outlive their map backing.
        drop(self.record_custody.take());
    }
}

impl<Id: Copy + Ord, P, R, S: PredicateSummary> InversePredicateTree<Id, P, R, S> {
    fn node(&self, id: Id) -> &Record<Id, P, R, S> {
        // Private links are installed only with their actual owned record and
        // unlinked before removal; callers cannot forge a reachable coordinate.
        self.records.get(&id).expect("reachable predicate record")
    }
    fn node_mut(&mut self, id: Id) -> &mut Record<Id, P, R, S> {
        self.records
            .get_mut(&id)
            .expect("reachable predicate record")
    }
    fn height(&self, id: Option<Id>) -> u8 {
        id.map_or(0, |id| self.node(id).height)
    }

    pub fn len(&self) -> usize {
        self.records.len()
    }
    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }
    pub fn slots(&self) -> impl Iterator<Item = Id> + '_ {
        self.records.keys().copied()
    }

    fn topology_work(&self) -> Result<u64, InversePredicateTreeDenial> {
        let count = self
            .records
            .len()
            .checked_add(1)
            .ok_or(InversePredicateTreeDenial::CapacityOverflow)?;
        let levels = u64::from(usize::BITS - count.leading_zeros());
        // Each edit performs a fixed number of map accesses per AVL ancestor;
        // each mutable BTree lookup has at most 11 comparisons per level.
        levels
            .checked_mul(11 * 64)
            .and_then(|work| work.checked_mul(u64::from(self.height(self.root)) + 2))
            .ok_or(InversePredicateTreeDenial::CapacityOverflow)
    }

    pub fn insert<E: From<InversePredicateTreeDenial>>(
        &mut self,
        execution: &ExecutionRequest<'_, '_>,
        slot: Id,
        probe: P,
        receiver: R,
        own: S,
        mut checkpoint: impl FnMut(u64) -> Result<(), E>,
        mut compare: impl FnMut(&P, &P) -> Result<Ordering, E>,
    ) -> Result<(), E> {
        checkpoint(self.topology_work()?)?;
        if self.records.contains_key(&slot) {
            return Err(InversePredicateTreeDenial::DuplicateSlot.into());
        }
        let location = self.locate(slot, &probe, &mut compare)?;
        // Original grant quotes actual fixed-layout maximum BTree split backing.
        // Probe/receiver heaps have their own original grants, carried in P/R.
        let bytes = size_of::<(Id, Record<Id, P, R, S>)>()
            .checked_mul(11)
            .and_then(|n| n.checked_add(14 * size_of::<usize>()))
            .and_then(|n| n.checked_mul(2))
            .and_then(|n| u64::try_from(n).ok())
            .ok_or(InversePredicateTreeDenial::CapacityOverflow)?;
        let memory = execution
            .reserve_retained_memory(bytes)
            .map_err(InversePredicateTreeDenial::Request)?;
        checkpoint(0)?;
        self.attach(
            slot,
            Record {
                probe,
                receiver,
                aggregate: own.clone(),
                own,
                parent: None,
                children: [None; 2],
                extrema: [slot; 2],
                height: 1,
                _memory: memory,
            },
            location,
        );
        Ok(())
    }

    fn locate<E>(
        &self,
        slot: Id,
        probe: &P,
        compare: &mut impl FnMut(&P, &P) -> Result<Ordering, E>,
    ) -> Result<(Option<Id>, usize), E> {
        let mut parent = None;
        let mut side = 0;
        let mut next = self.root;
        while let Some(id) = next {
            let node = self.node(id);
            let order = compare(probe, &node.probe)?.then_with(|| slot.cmp(&id));
            parent = Some(id);
            side = usize::from(order == Ordering::Greater);
            next = node.children[side];
        }
        Ok((parent, side))
    }

    fn attach(&mut self, slot: Id, mut record: Record<Id, P, R, S>, location: (Option<Id>, usize)) {
        let (parent, side) = location;
        record.parent = parent;
        self.records.insert(slot, record);
        if let Some(parent) = parent {
            self.node_mut(parent).children[side] = Some(slot);
        } else {
            self.root = Some(slot);
        }
        self.rebalance(parent);
    }

    /// Visit only reachable records. A rejected enclosure prunes both children.
    /// The receiver callback validates this exact node's predicate separately.
    pub fn visit<E>(
        &self,
        mut checkpoint: impl FnMut(u64) -> Result<(), E>,
        region: &mut impl FnMut(&S, [&P; 2]) -> Result<bool, E>,
        receive: &mut impl FnMut(Id, &P, &R) -> Result<(), E>,
    ) -> Result<(), E> {
        self.walk(self.root, &mut checkpoint, region, receive)
    }

    fn walk<E>(
        &self,
        id: Option<Id>,
        checkpoint: &mut impl FnMut(u64) -> Result<(), E>,
        region: &mut impl FnMut(&S, [&P; 2]) -> Result<bool, E>,
        receive: &mut impl FnMut(Id, &P, &R) -> Result<(), E>,
    ) -> Result<(), E> {
        let Some(id) = id else {
            return Ok(());
        };
        let levels = u64::from(usize::BITS - self.records.len().leading_zeros());
        checkpoint(44 * levels)?;
        let node = self.node(id);
        if !region(
            &node.aggregate,
            [
                &self.node(node.extrema[0]).probe,
                &self.node(node.extrema[1]).probe,
            ],
        )? {
            return Ok(());
        }
        receive(id, &node.probe, &node.receiver)?;
        self.walk(node.children[0], checkpoint, region, receive)?;
        self.walk(node.children[1], checkpoint, region, receive)
    }
}
