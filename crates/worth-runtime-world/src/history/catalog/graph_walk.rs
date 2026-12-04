//! Run retained graph algorithms with the original request's work control.
use std::cell::{Cell, RefCell};

use worth_execution::{ExecutionRequest, MapKernelContext, MapKernelStop, WorkCeilingDenial};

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

pub(super) struct MeteredView<'view, 'stage, 'scope, 'request> {
    catalog: CatalogView<'view>,
    context: RefCell<&'stage mut MapKernelContext<'scope, 'request>>,
    stopped: Cell<Option<MapKernelStop>>,
}
impl RetainedHistory for MeteredView<'_, '_, '_, '_> {
    fn read(&self, commit: u64) -> Option<RetainedCommit> {
        if let Err(stop) = self.context.borrow_mut().checkpoint(1) {
            self.stopped.set(Some(stop));
            return None;
        }
        self.catalog.read(commit)
    }
}

pub(super) fn read<T>(
    execution: &ExecutionRequest<'_, '_>,
    state: &CompositeHistoryCatalogState,
    find: impl FnOnce(&MeteredView<'_, '_, '_, '_>) -> Result<T, WalkDenial>,
) -> Result<T, CompositeMergeBaseDenial> {
    let mut walked = None;
    let stage = execution.run_native_with_checkpoint(|context| {
        let view = MeteredView {
            catalog: CatalogView(state),
            context: RefCell::new(context),
            stopped: Cell::new(None),
        };
        let answer = find(&view);
        walked = Some(match view.stopped.get() {
            Some(stop) => Err(CompositeHistoryCatalogDenial::InspectionRequest(
                WorkCeilingDenial::Stopped(stop),
            )
            .into()),
            None => answer.map_err(CompositeMergeBaseDenial::from),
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
