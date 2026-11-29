//! Exact retained workspace history through its World observation port.

use worth_execution::ExecutionRequest;
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_execution::facade::application_home_integration::home_world_ports;
use worth_runtime_world::facade::{
    PreparedProductExactHistoryPage, ProductBranchObservation, ProductExactHistoryCursor,
    ProductExactHistoryDenial, RuntimeWorldServiceDenial,
};

use super::HomeBranches;

impl<S: ApplicationSchema, P> HomeBranches<'_, S, P> {
    /// Start at a retained product basis, including the original bases of a fork.
    pub fn open_exact_history(
        &self,
        request: ExecutionRequest<'_, '_>,
        target: &ProductBranchObservation,
    ) -> Result<ProductExactHistoryCursor, RuntimeWorldServiceDenial<ProductExactHistoryDenial>>
    {
        home_world_ports(self.home.graph_runtime())
            .observation_port()
            .open_exact_product_history(request, target)
    }

    /// Prepare one exact parent step. Accept the page on its original cursor
    /// to advance. A retired parent is reported by World for exact reads.
    pub fn prepare_exact_history_page<'request, 'authority>(
        &self,
        request: ExecutionRequest<'request, 'authority>,
        cursor: &ProductExactHistoryCursor,
    ) -> Result<
        PreparedProductExactHistoryPage<'request, 'authority>,
        RuntimeWorldServiceDenial<ProductExactHistoryDenial>,
    > {
        home_world_ports(self.home.graph_runtime())
            .observation_port()
            .prepare_exact_product_history_page(request, cursor)
    }
}
