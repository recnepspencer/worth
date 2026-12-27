//! The program a graph runs: what each node is, how it computes and how
//! many row sources there are. Every branch
//! forked from a graph shares one schema behind an `Arc`, so a fork never
//! copies a computation.

use worth_ptree::{CountAndMaxStamp, NodeStore, RegionLaw};

use crate::graph::node::{Settlement, SignalFamily};
use crate::graph::paged::Paged;

pub(crate) enum Kind<K, V, R, N, G: RegionLaw>
where
    N: NodeStore<K, R, CountAndMaxStamp>,
{
    Input,
    Derived(SignalFamily<K, V, R, N, G>),
    /// A slot a removal vacated, free for the next node declared.
    Removed,
}

impl<K, V, R, N: NodeStore<K, R, CountAndMaxStamp>, G: RegionLaw> Kind<K, V, R, N, G> {
    /// Whether this is a derived node settled after every commit.
    pub(crate) fn is_eager(&self) -> bool {
        matches!(self, Self::Derived(derived) if derived.settlement == Settlement::Eager)
    }
}

impl<K, V, R, N: NodeStore<K, R, CountAndMaxStamp>, G: RegionLaw> Clone for Kind<K, V, R, N, G> {
    fn clone(&self) -> Self {
        match self {
            Self::Input => Self::Input,
            Self::Derived(derived) => Self::Derived(derived.clone()),
            Self::Removed => Self::Removed,
        }
    }
}

/// Immutable once a branch shares it: declaring or removing a node or
/// declaring a source on a forked graph gives that graph its own copy, so
/// the fork it came from never sees the change. The copy shares the kinds'
/// pages and copies only the page it changes, never one computation.
pub(crate) struct GraphSchema<K, V, R, N, G: RegionLaw>
where
    N: NodeStore<K, R, CountAndMaxStamp>,
{
    pub(crate) kinds: Paged<Kind<K, V, R, N, G>>,
    pub(crate) sources: usize,
}

impl<K, V, R, N: NodeStore<K, R, CountAndMaxStamp>, G: RegionLaw> Clone
    for GraphSchema<K, V, R, N, G>
{
    fn clone(&self) -> Self {
        Self {
            kinds: self.kinds.clone(),
            sources: self.sources,
        }
    }
}

impl<K, V, R, N: NodeStore<K, R, CountAndMaxStamp>, G: RegionLaw> GraphSchema<K, V, R, N, G> {
    pub(crate) fn new() -> Self {
        Self {
            kinds: Paged::default(),
            sources: 0,
        }
    }

    // There is one kind per node slot, so a slot past the end is never
    // asked about; it would read as no node of any kind.

    pub(crate) fn derived(&self, node: usize) -> Option<&SignalFamily<K, V, R, N, G>> {
        match self.kinds.get(node) {
            Some(Kind::Input | Kind::Removed) | None => None,
            Some(Kind::Derived(derived)) => Some(derived),
        }
    }

    pub(crate) fn is_input(&self, node: usize) -> bool {
        matches!(self.kinds.get(node), Some(Kind::Input))
    }

    pub(crate) fn is_removed(&self, node: usize) -> bool {
        matches!(self.kinds.get(node), Some(Kind::Removed))
    }

    pub(crate) fn is_eager(&self, node: usize) -> bool {
        self.kinds.get(node).is_some_and(Kind::is_eager)
    }
}
