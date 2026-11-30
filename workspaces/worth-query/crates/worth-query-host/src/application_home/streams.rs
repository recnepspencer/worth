//! Read the performed publication stream from the Home's history owner.

use std::num::NonZeroUsize;

use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_runtime_world::facade::{
    CompositeHistoryCatalogDenial, RuntimeWorldFundedPublicationPage,
    RuntimeWorldPublicationCursor, RuntimeWorldServiceDenial,
};

use super::{HomeWorldAccessDenial, WorthQueryApplicationHome};
use crate::session::WorthQueryHostSession;

/// Cursors track each reader's position independently. Pages carry the
/// original publication evidence and are funded by the caller's session.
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
        session: &WorthQueryHostSession<'_, Schema, Program>,
        after: Option<&RuntimeWorldPublicationCursor>,
        maximum: NonZeroUsize,
    ) -> Result<
        RuntimeWorldFundedPublicationPage,
        HomeWorldAccessDenial<RuntimeWorldServiceDenial<CompositeHistoryCatalogDenial>>,
    > {
        self.home.access_world_with(session, |request| {
            self.home
                .performed_publication_page(request, after, maximum)
        })
    }
}
