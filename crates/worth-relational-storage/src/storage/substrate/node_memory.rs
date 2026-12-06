//! Construction-time reservation for actual tree nodes and their fixed pages.
use crate::execution::denial_cause::RelationalExecutionDenialCause as Cause;
use std::cell::Cell;
use worth_execution::{
    ExecutionMemoryReservation, ExecutionRequest, MapKernelContext, MapKernelStop,
    WorkCeilingDenial,
};

/// How the nodes of one persistent write admit their backing.
#[derive(Clone, Copy)]
pub(super) struct NodeScope<'s> {
    request: ExecutionRequest<'s, 's>,
    admission: Admission<'s>,
}

#[derive(Clone, Copy)]
enum Admission<'s> {
    /// Each node opens its own checkpoint of the original request.
    Standalone,
    /// Every node shares the write's one checkpoint. Opening a checkpoint
    /// costs several heap allocations; a path pays it once, not per node.
    Shared(&'s MapKernelContext<'s, 's>),
    /// No checkpoint yet. A write that changes nothing before its first
    /// reservation stops there and `scoped` reruns it in a shared checkpoint;
    /// a write over an already-unique path opens none.
    Deferred(&'s Cell<bool>),
}

impl NodeScope<'_> {
    pub(super) fn consult(&self) -> Result<(), Cause> {
        Ok(self.request.consult()?)
    }
}

/// Each node of a write that may change the tree before a later reservation
/// (such as an AVL removal) opens its own checkpoint.
pub(super) fn standalone<'s>(request: Option<&ExecutionRequest<'s, 's>>) -> Option<NodeScope<'s>> {
    request.map(|&request| NodeScope {
        request,
        admission: Admission::Standalone,
    })
}

/// Run one persistent write whose first reservation precedes every change it
/// makes. It runs without a checkpoint first; if a node needs backing, it
/// reruns with every node in one checkpoint of the original request. A
/// refusal inside keeps its exact cause, as `reserve_retained_memory` does.
pub(super) fn scoped<R>(
    request: Option<&ExecutionRequest<'_, '_>>,
    mut write: impl FnMut(Option<NodeScope<'_>>) -> Result<R, Cause>,
) -> Result<R, Cause> {
    let Some(&request) = request else {
        return write(None); // Existing ordinary image/maintenance construction.
    };
    let needed = Cell::new(false);
    let unique = write(Some(NodeScope {
        request,
        admission: Admission::Deferred(&needed),
    }));
    if !needed.get() {
        return unique;
    }
    checkpointed(request, write)
}

/// Run one write that spans several persistent structures (a record birth
/// pushes every column of its row) with all of their nodes reserving inside
/// a single checkpoint of the original request. Unlike `scoped` it runs once:
/// earlier columns change before a later one reserves, so it cannot stop and
/// rerun. A refusal inside keeps its exact cause, as `scoped` does.
pub(super) fn shared<R, E: From<Cause>>(
    request: Option<&ExecutionRequest<'_, '_>>,
    write: impl FnOnce(Option<NodeScope<'_>>) -> Result<R, E>,
) -> Result<R, E> {
    match request {
        Some(&request) => checkpointed(request, write),
        None => write(None), // Existing ordinary image/maintenance construction.
    }
}

/// Run `write` once with every node sharing one checkpoint of `request`.
fn checkpointed<R, E: From<Cause>>(
    request: ExecutionRequest<'_, '_>,
    write: impl FnOnce(Option<NodeScope<'_>>) -> Result<R, E>,
) -> Result<R, E> {
    #[cfg(test)]
    CHECKPOINTS.set(CHECKPOINTS.get() + 1);
    let mut written = None;
    let outcome = request.run_native_with_checkpoint(|context| {
        written = Some(match context.poll() {
            Err(stop) => Err(Cause::from(WorkCeilingDenial::Stopped(stop)).into()),
            Ok(()) => write(Some(NodeScope {
                request,
                admission: Admission::Shared(context),
            })),
        });
    });
    match (outcome, written) {
        (Ok(_), Some(written)) => written,
        // A real classified refusal can mark the enclosing scope stopped.
        // Only that generic handoff may preserve the earlier exact cause.
        (Err(WorkCeilingDenial::Stopped(MapKernelStop::NestedStopped)), Some(Err(cause))) => {
            Err(cause)
        }
        (Err(cause), _) => Err(Cause::from(cause).into()),
        (Ok(_), None) => unreachable!("a completed checkpoint runs its write"),
    }
}

/// Admit one node's backing for its write.
pub(super) fn reserve(
    scope: Option<NodeScope<'_>>,
    bytes: Option<u64>,
) -> Result<Option<ExecutionMemoryReservation>, Cause> {
    let bytes = bytes.ok_or(Cause::ChargedBytesOverflow)?;
    let Some(scope) = scope else {
        return Ok(None); // Existing ordinary image/maintenance construction.
    };
    scope.consult()?;
    match scope.admission {
        Admission::Standalone => Ok(scope.request.reserve_retained_memory(bytes)?),
        Admission::Shared(context) => Ok(scope
            .request
            .reserve_retained_memory_in_stage(context, bytes)?),
        Admission::Deferred(needed) => {
            // Stop before any change; `scoped` discards this placeholder.
            needed.set(true);
            Err(Cause::ChargedBytesOverflow)
        }
    }
}

/// Admit one standalone backing in its own checkpoint.
pub(super) fn reserve_for_request(
    request: Option<&ExecutionRequest<'_, '_>>,
    bytes: Option<u64>,
) -> Result<Option<ExecutionMemoryReservation>, Cause> {
    reserve(standalone(request), bytes)
}

pub(super) fn array<T>(count: usize) -> Option<u64> {
    u64::try_from(std::alloc::Layout::array::<T>(count).ok()?.size()).ok()
}

#[cfg(test)]
thread_local! {
    /// Checkpoints this thread's node writes opened; a unit court reads it.
    pub(super) static CHECKPOINTS: Cell<usize> = const { Cell::new(0) };
}
