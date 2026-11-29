//! Read the performed publication stream from the Home's history owner.

use std::num::NonZeroUsize;

use worth_execution::ExecutionRequest;
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_execution::facade::application_home_integration::home_world_ports;
use worth_runtime_world::facade::{
    CompositeHistoryCatalogDenial, RuntimeWorldFundedPublicationPage,
    RuntimeWorldPublicationCursor, RuntimeWorldServiceDenial,
};

use super::WorthQueryApplicationHome;

/// Cursors track each reader's position independently. Pages carry the
/// original publication evidence and are funded by the caller.
pub struct HomeStreams<'home, Schema, Program> {
    home: &'home WorthQueryApplicationHome<Schema, Program>,
}

impl<Schema, Program> WorthQueryApplicationHome<Schema, Program> {
    pub fn streams(&self) -> HomeStreams<'_, Schema, Program> {
        HomeStreams { home: self }
    }
}

impl<Schema: ApplicationSchema, Program> HomeStreams<'_, Schema, Program> {
    pub fn performed_publication_page(
        &self,
        request: &ExecutionRequest<'_, '_>,
        after: Option<&RuntimeWorldPublicationCursor>,
        maximum: NonZeroUsize,
    ) -> Result<
        RuntimeWorldFundedPublicationPage,
        RuntimeWorldServiceDenial<CompositeHistoryCatalogDenial>,
    > {
        home_world_ports(self.home.graph_runtime())
            .inspection_port()
            .performed_publication_page_with_request(request, after, maximum)
    }
}
