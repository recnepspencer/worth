//! A retained native index image with constant-time node addressing.
mod range;

use super::*;
use worth_execution::{
    ExecutionArray, ExecutionRequest, ExecutionRequestArrayBuilder, ExecutionRequestArrayDenial,
    ExecutionWorkLoan, ExecutionWorkLoanDenial, MapKernelStop, WorkCeilingDenial,
};

/// Domain algebra for the ordinary augmented tree.
///
/// The slot's ordering must be stable, and each slot must carry one immutable
/// domain key throughout the build. A summary must fit in an inline value. Heap-backed exact summaries can
/// instead use the checked-source verifier with provider-owned nodes.
///
/// ```compile_fail,E0277
/// use worth_relational_indexes::RelationalAugmentedIndexDomain;
/// struct Allocating;
/// impl RelationalAugmentedIndexDomain<u64> for Allocating {
///     type Summary = Vec<u64>;
///     fn source_summary(&self, slot: u64) -> Vec<u64> { vec![slot] }
///     fn combine(&self, _left: &Vec<u64>, right: &Vec<u64>) -> Vec<u64> { right.clone() }
/// }
/// ```
pub trait RelationalAugmentedIndexDomain<Slot: Copy + Ord> {
    type Summary: Copy + Eq;

    /// Compare domain keys. Ties break by the immutable slot's own order.
    fn compare(
        &self,
        _left: Slot,
        _right: Slot,
        _work: &ExecutionWorkLoan,
    ) -> Result<Ordering, ExecutionWorkLoanDenial> {
        Ok(Ordering::Equal)
    }

    fn source_summary(&self, slot: Slot) -> Self::Summary;
    /// Associative, bounded work. Arguments follow ascending key order.
    fn combine(&self, left: &Self::Summary, right: &Self::Summary) -> Self::Summary;
}

#[derive(Debug)]
pub enum AugmentedIndexDenial {
    Allocation(ExecutionRequestArrayDenial),
    Request(WorkCeilingDenial),
    Work(ExecutionWorkLoanDenial),
    Tree(AugmentedTreeFault),
}

type Node<D, Slot> =
    AugmentedNode<usize, Slot, <D as RelationalAugmentedIndexDomain<Slot>>::Summary>;

/// One immutable snapshot derived from an admitted input roster.
pub struct RelationalAugmentedIndex<D: RelationalAugmentedIndexDomain<Slot>, Slot: Copy + Ord> {
    domain: D,
    nodes: ExecutionArray<Option<Node<D, Slot>>>,
    root: Option<usize>,
}

impl<D: RelationalAugmentedIndexDomain<Slot>, Slot: Copy + Ord> RelationalAugmentedIndex<D, Slot> {
    /// Build an isolated image under one original request. O(N log N) node
    /// operations and O(N) storage. Publish only when the request hands off.
    pub fn build(
        domain: D,
        slots: impl ExactSizeIterator<Item = Slot>,
        execution: ExecutionRequest<'_, '_>,
    ) -> Result<Self, AugmentedIndexDenial> {
        let mut built = None;
        let outcome = execution.run_native_with_checkpoint(|context| {
            built = Some(
                context
                    .work_loan(&execution)
                    .map_err(AugmentedIndexDenial::Request)
                    .and_then(|work| Self::build_in_scope(domain, slots, execution, &work)),
            );
        });
        match (outcome, built) {
            (Ok(_), Some(built)) => built,
            (Err(WorkCeilingDenial::Stopped(MapKernelStop::NestedStopped)), Some(Err(cause))) => {
                Err(cause)
            }
            (Err(cause), _) => Err(AugmentedIndexDenial::Request(cause)),
            (Ok(_), None) => unreachable!("completed index build callback"),
        }
    }

    fn build_in_scope(
        domain: D,
        slots: impl ExactSizeIterator<Item = Slot>,
        execution: ExecutionRequest<'_, '_>,
        work: &ExecutionWorkLoan,
    ) -> Result<Self, AugmentedIndexDenial> {
        let capacity = slots.len();
        let mut array = ExecutionRequestArrayBuilder::allocate(execution, capacity)
            .map_err(AugmentedIndexDenial::Allocation)?;
        for _ in 0..capacity {
            work.checkpoint(1).map_err(AugmentedIndexDenial::Work)?;
            array.push(None).map_err(AugmentedIndexDenial::Allocation)?;
        }
        let mut writer = Build {
            domain: &domain,
            nodes: array,
            work,
            frontier: 0,
        };
        let mut root = None;
        for slot in slots {
            work.checkpoint(1).map_err(AugmentedIndexDenial::Work)?;
            root = Some(augment_insert(
                &mut writer,
                root,
                slot,
                domain.source_summary(slot),
            )?);
        }
        work.poll().map_err(AugmentedIndexDenial::Work)?;
        let nodes = writer
            .nodes
            .seal()
            .map_err(AugmentedIndexDenial::Allocation)?;
        Ok(Self {
            domain,
            nodes,
            root,
        })
    }

    /// Read the cached fold of the entire image in O(1) time.
    pub fn root_summary(
        &self,
        work: &ExecutionWorkLoan,
    ) -> Result<Option<D::Summary>, AugmentedIndexDenial> {
        work.checkpoint(1).map_err(AugmentedIndexDenial::Work)?;
        self.root
            .map(|root| self.node(root).map(|node| node.summary))
            .transpose()
    }

    fn node(&self, id: usize) -> Result<Node<D, Slot>, AugmentedIndexDenial> {
        self.nodes
            .get(id)
            .copied()
            .flatten()
            .ok_or(AugmentedIndexDenial::Tree(AugmentedTreeFault::MissingNode))
    }
}

struct Build<'a, 'request, 'authority, D: RelationalAugmentedIndexDomain<Slot>, Slot: Copy + Ord> {
    domain: &'a D,
    nodes: ExecutionRequestArrayBuilder<'request, 'authority, Option<Node<D, Slot>>>,
    work: &'a ExecutionWorkLoan,
    frontier: usize,
}

impl<D: RelationalAugmentedIndexDomain<Slot>, Slot: Copy + Ord> AugmentedTreeEdit
    for Build<'_, '_, '_, D, Slot>
{
    type Id = usize;
    type Slot = Slot;
    type Summary = D::Summary;
    type Error = AugmentedIndexDenial;

    fn checkpoint(&self, work: u64) -> Result<(), Self::Error> {
        self.work
            .checkpoint(work)
            .map_err(AugmentedIndexDenial::Work)
    }

    fn refuse(&self, fault: AugmentedTreeFault) -> Self::Error {
        AugmentedIndexDenial::Tree(fault)
    }

    fn compare(&self, left: Slot, right: Slot) -> Result<Ordering, Self::Error> {
        self.domain
            .compare(left, right, self.work)
            .map_err(AugmentedIndexDenial::Work)
    }

    fn fold(&self, parts: [Option<&D::Summary>; 3]) -> Result<D::Summary, Self::Error> {
        fold_copy_summaries(
            parts,
            |work| self.checkpoint(work),
            |left, right| Ok(self.domain.combine(left, right)),
        )?
        .ok_or_else(|| self.refuse(AugmentedTreeFault::MissingNode))
    }

    fn get(&self, id: usize) -> Result<Node<D, Slot>, Self::Error> {
        self.nodes
            .elements()
            .get(id)
            .copied()
            .flatten()
            .ok_or_else(|| self.refuse(AugmentedTreeFault::MissingNode))
    }

    fn push(&mut self, node: Node<D, Slot>) -> Result<usize, Self::Error> {
        let id = self.frontier;
        self.replace(id, node)?;
        self.frontier += 1;
        Ok(id)
    }

    fn replace(&mut self, id: usize, node: Node<D, Slot>) -> Result<(), Self::Error> {
        self.nodes
            .replace_initialized(id, Some(node))
            .map_err(AugmentedIndexDenial::Allocation)
    }

    fn remove(&mut self, id: usize) -> Result<(), Self::Error> {
        self.nodes
            .replace_initialized(id, None)
            .map_err(AugmentedIndexDenial::Allocation)
    }
}
