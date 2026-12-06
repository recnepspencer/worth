//! Where a capture puts the members it isolates from canonical records: the
//! bounded chunks of managed-index artifacts.
use worth_execution::ExecutionImmutableBytes;
use worth_relational_storage::internal_port::durability::medium::cold_source::RelationalDurableMemberLocator;

/// How one capture places its isolated members.
pub enum RelationalIsolatedMemberPlacement<'sink> {
    /// The capture keeps each chunk as a new member and publication writes
    /// it, so the capture holds every chunk until it is published.
    Retained,
    /// Each chunk goes to the destination as soon as it is encoded and the
    /// capture keeps only its locator, so it holds one chunk at a time.
    Streamed(&'sink mut dyn RelationalIsolatedMemberSink),
}

/// A destination that makes one isolated member durable before returning.
pub trait RelationalIsolatedMemberSink {
    /// Makes `bytes`, a complete member frame addressed by `locator`, durable
    /// outside any selected value, or refuses. The bytes move in, so the
    /// capture holds none of them once this returns. A refusing destination
    /// keeps its own cause; the capture stops with `IsolatedMemberPlacement`.
    fn place(
        &mut self,
        locator: RelationalDurableMemberLocator,
        bytes: ExecutionImmutableBytes,
    ) -> Result<(), RelationalIsolatedMemberRefusal>;
}

/// The destination refused one isolated member and kept the cause.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RelationalIsolatedMemberRefusal;
