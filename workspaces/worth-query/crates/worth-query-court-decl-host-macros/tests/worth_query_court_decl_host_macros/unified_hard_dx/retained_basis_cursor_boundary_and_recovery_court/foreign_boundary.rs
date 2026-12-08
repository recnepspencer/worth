use super::{DaymarkProgram, DaymarkSchema, TaskRow, TasksByTitle};
use worth_query_host::facade::{
    historical_cursor::{
        admit_executed_historical_page, lower_window_request, AdmittedQueryWindowPage,
        AdmittedQueryWindowSource, ExecutionRequest, HistoricalReadDenial, HistoricalWindowRequest,
    },
    primary_graph::{WorthQueryApplicationRootWindow, WorthQueryApplicationRootWindowBoundary},
    WorthQueryHostSession, WorthQuerySessionQuery,
};

pub(super) struct ForeignBoundarySource<'home> {
    pub(super) branch_session: WorthQueryHostSession<'home, DaymarkSchema, DaymarkProgram>,
    pub(super) foreign_boundary: Option<WorthQueryApplicationRootWindowBoundary>,
}

impl AdmittedQueryWindowSource<TaskRow> for ForeignBoundarySource<'_> {
    fn read_window(
        &mut self,
        _execution: &ExecutionRequest<'_, '_>,
        window: HistoricalWindowRequest,
    ) -> Result<AdmittedQueryWindowPage<TaskRow>, HistoricalReadDenial> {
        let boundary = self.foreign_boundary.take().expect("foreign boundary once");
        let forged_window =
            WorthQueryApplicationRootWindow::after(boundary, lower_window_request(window).width());
        let page = TasksByTitle { project: 2 }
            .execute_in_session(&self.branch_session, None, Some(forged_window), None)
            .expect("query executes on retained snapshot with foreign boundary")
            .into_root_window_page()
            .expect("window page emitted");
        admit_executed_historical_page(page)
    }
}
