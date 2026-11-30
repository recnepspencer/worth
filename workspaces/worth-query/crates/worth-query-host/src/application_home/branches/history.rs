//! Exact retained workspace history through its World observation port.

use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_execution::facade::application_home_integration::home_world_ports;
use worth_runtime_world::facade::{
    ProductBranchObservation, ProductExactHistoryCursor, ProductExactHistoryDenial,
    ProductExactHistoryPage, RuntimeWorldServiceDenial,
};

use super::HomeBranches;
use crate::application_home::HomeWorldAccessDenial;
use crate::session::WorthQueryHostSession;

type HistoryDenial = HomeWorldAccessDenial<RuntimeWorldServiceDenial<ProductExactHistoryDenial>>;

impl<S: ApplicationSchema, P> HomeBranches<'_, S, P> {
    /// Start at a retained product basis, including the original bases of a fork.
    pub fn open_exact_history(
        &self,
        session: &WorthQueryHostSession<'_, S, P>,
        target: &ProductBranchObservation,
    ) -> Result<ProductExactHistoryCursor, HistoryDenial> {
        self.home.access_world_with(session, |request| {
            home_world_ports(self.home.graph_runtime())
                .observation_port()
                .open_exact_product_history(*request, target)
        })
    }

    /// Read one exact parent step and the cursor that continues after it.
    /// `cursor` is unchanged, so a refused or repeated read keeps its position.
    /// A retired parent is reported by World for exact reads.
    pub fn exact_history_page(
        &self,
        session: &WorthQueryHostSession<'_, S, P>,
        cursor: &ProductExactHistoryCursor,
    ) -> Result<(ProductExactHistoryPage, ProductExactHistoryCursor), HistoryDenial> {
        self.home.access_world_with(session, |request| {
            let prepared = home_world_ports(self.home.graph_runtime())
                .observation_port()
                .prepare_exact_product_history_page(*request, cursor)?;
            cursor
                .accept_page(prepared)
                .map_err(RuntimeWorldServiceDenial::Denied)
        })
    }
}
