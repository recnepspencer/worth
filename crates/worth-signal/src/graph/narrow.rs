//! Graph-local indices narrowed to the 32 bits they are stored in.

/// The low 32 bits of `index`: the index itself for every node slot, since a
/// graph holds fewer than `MAX_NODES` (`u32::MAX`) nodes, and for every
/// source and read ordinal of a graph with fewer than 2^32 of them.
pub(crate) fn low_u32(index: usize) -> u32 {
    let [b0, b1, b2, b3, ..] = index.to_le_bytes();
    u32::from_le_bytes([b0, b1, b2, b3])
}
