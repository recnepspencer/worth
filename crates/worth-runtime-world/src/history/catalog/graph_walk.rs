//! Run retained graph algorithms with the original request's work control.
use std::cell::RefCell;

use worth_execution::{
    ExecutionMemoryReservation, ExecutionRequest, LeaseDenial, MapKernelContext, MapKernelStop,
    WorkCeilingDenial,
};

use super::merge_base::CatalogView;
use super::{
    CompositeHistoryCatalogDenial, CompositeHistoryCatalogState, CompositeMergeBaseDenial,
};
use crate::history::dag::{RetainedCommit, RetainedHistory, WalkDenial};

pub(super) fn charge(
    execution: &ExecutionRequest<'_, '_>,
    visits: usize,
) -> Result<(), CompositeMergeBaseDenial> {
    use CompositeHistoryCatalogDenial::InspectionRequest;
    execution
        .run_native_with_checkpoint(|context| context.checkpoint(visits as u64))
        .map_err(InspectionRequest)?
        .0
        .map_err(WorkCeilingDenial::Stopped)
        .map_err(InspectionRequest)?;
    Ok(())
}

pub(super) struct MeteredView<'view, 'stage, 'scope, 'kernel, 'request, 'authority> {
    catalog: CatalogView<'view>,
    context: RefCell<&'stage mut MapKernelContext<'scope, 'kernel>>,
    request: ExecutionRequest<'request, 'authority>,
    backing: RefCell<WalkBacking>,
    stopped: RefCell<Option<WorkCeilingDenial>>,
}
impl RetainedHistory for MeteredView<'_, '_, '_, '_, '_, '_> {
    fn read(&self, commit: u64) -> Option<RetainedCommit> {
        let mut context = self.context.borrow_mut();
        let admitted = context
            .checkpoint(1)
            .map_err(WorkCeilingDenial::Stopped)
            .and_then(|()| self.backing.borrow_mut().admit_read(self.request, &context));
        if let Err(stop) = admitted {
            self.stopped.replace(Some(stop));
            return None;
        }
        self.catalog.read(commit)
    }
}

pub(super) fn read<'request, 'authority, T>(
    execution: &ExecutionRequest<'request, 'authority>,
    state: &CompositeHistoryCatalogState,
    find: impl FnOnce(&MeteredView<'_, '_, '_, '_, 'request, 'authority>) -> Result<T, WalkDenial>,
) -> Result<T, CompositeMergeBaseDenial> {
    read_backed(execution, state, find).map(|(value, _backing)| value)
}

/// Keep the walk's funding where the walk returns an owned collection.
pub(super) fn read_backed<'request, 'authority, T>(
    execution: &ExecutionRequest<'request, 'authority>,
    state: &CompositeHistoryCatalogState,
    find: impl FnOnce(&MeteredView<'_, '_, '_, '_, 'request, 'authority>) -> Result<T, WalkDenial>,
) -> Result<(T, Option<ExecutionMemoryReservation>), CompositeMergeBaseDenial> {
    let mut walked = None;
    let stage = execution.run_native_with_checkpoint(|context| {
        let view = MeteredView {
            catalog: CatalogView(state),
            context: RefCell::new(context),
            request: *execution,
            backing: RefCell::default(),
            stopped: RefCell::default(),
        };
        let answer = find(&view);
        walked = Some(match view.stopped.into_inner() {
            Some(stop) => Err(CompositeHistoryCatalogDenial::InspectionRequest(stop).into()),
            None => answer
                .map(|value| (value, view.backing.into_inner().memory))
                .map_err(CompositeMergeBaseDenial::from),
        });
    });
    match (stage, walked) {
        (Ok(_), Some(answer)) => answer,
        (Err(WorkCeilingDenial::Stopped(MapKernelStop::NestedStopped)), Some(Err(cause))) => {
            Err(cause)
        }
        (Err(cause), _) => Err(CompositeHistoryCatalogDenial::InspectionRequest(cause).into()),
        (Ok(_), None) => unreachable!("completed history graph walk"),
    }
}

/// A read adds at most one frontier entry and one result row. The factor
/// covers geometric vector growth and the two initial entries of a walk.
#[derive(Default)]
struct WalkBacking {
    reads: u64,
    admitted: u64,
    memory: Option<ExecutionMemoryReservation>,
}

impl WalkBacking {
    fn admit_read(
        &mut self,
        request: ExecutionRequest<'_, '_>,
        context: &MapKernelContext<'_, '_>,
    ) -> Result<(), WorkCeilingDenial> {
        self.reads += 1;
        if self.reads <= self.admitted || !context.has_accounting() {
            return Ok(());
        }
        const ENTRY_BYTES: u64 = 4
            * (std::mem::size_of::<crate::history::dag::FrontierCommit>()
                + std::mem::size_of::<u64>()) as u64;
        let capacity = self.reads.next_power_of_two().max(4);
        let bytes = capacity * ENTRY_BYTES;
        match &mut self.memory {
            Some(memory) => memory.resize(bytes).map_err(|cause| {
                WorkCeilingDenial::Admission(LeaseDenial::MemoryExhausted(cause))
            })?,
            None => self.memory = request.reserve_retained_memory_in_stage(context, bytes)?,
        }
        self.admitted = capacity;
        Ok(())
    }
}
