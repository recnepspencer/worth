//! Graph-local node and source identities.

use std::fmt;

/// The low 32 bits of `index`: the index itself for every node slot, since a
/// graph holds fewer than `MAX_NODES` (`u32::MAX`) nodes, and for every
/// source and read ordinal of a graph with fewer than 2^32 of them.
pub(crate) fn low_u32(index: usize) -> u32 {
    let [b0, b1, b2, b3, ..] = index.to_le_bytes();
    u32::from_le_bytes([b0, b1, b2, b3])
}

/// A node of a [`Graph`](crate::Graph): an input or a derived value.
///
/// An id names one node for as long as it lives. A removed node's slot may
/// be reused by a later node, under a new generation, so an id kept from
/// before the removal is refused rather than taken for the newcomer.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct NodeId {
    index: u32,
    generation: u32,
}

impl NodeId {
    pub(crate) fn new(index: usize, generation: u32) -> Self {
        Self {
            index: low_u32(index),
            generation,
        }
    }

    pub(crate) fn index(self) -> usize {
        worth_id::u32_to_usize(self.index)
    }

    pub(crate) fn generation(self) -> u32 {
        self.generation
    }
}

impl fmt::Display for NodeId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.generation {
            0 => write!(formatter, "node {}", self.index),
            generation => write!(formatter, "node {} (reuse {generation})", self.index),
        }
    }
}

/// A keyed source of input rows in a [`Graph`](crate::Graph).
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct SourceId(u32);

impl SourceId {
    pub(crate) fn new(index: usize) -> Self {
        Self(low_u32(index))
    }

    pub(crate) fn index(self) -> usize {
        worth_id::u32_to_usize(self.0)
    }
}
