use worth_query_host::facade::{
    historical_cursor::{
        admit_executed_historical_page, AdmittedQueryWindowPage, AdmittedQueryWindowSource,
        ExecutionRequest, HistoricalReadDenial, HistoricalWindowRequest, KnownProjectedHeapBytes,
    },
    primary_graph::WorthQueryApplicationRootWindowPage,
};

pub(in super::super) struct OneShotPageSource<Row>(
    pub(in super::super) Option<WorthQueryApplicationRootWindowPage<Row>>,
);

impl<Row: KnownProjectedHeapBytes + Send> AdmittedQueryWindowSource<Row>
    for OneShotPageSource<Row>
{
    fn read_window(
        &mut self,
        _execution: &ExecutionRequest<'_, '_>,
        _window: HistoricalWindowRequest,
    ) -> Result<AdmittedQueryWindowPage<Row>, HistoricalReadDenial> {
        let page = self.0.take().expect("one-shot test page consumed once");
        admit_executed_historical_page(page)
    }
}
