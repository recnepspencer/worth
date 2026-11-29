//! Installed inbound verifier, atomic receive, and bounded owner continuation.

use super::WorthQueryApplicationHome;
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_publication::facade::application_entry::{
    WorthQueryApplicationInboundOccurrences, WorthQueryApplicationInboundOccurrencesExt as _,
};

impl<Schema: ApplicationSchema, Program> WorthQueryApplicationHome<Schema, Program> {
    /// Receive and maintain inbound completions under this Home's installed source.
    pub fn inbound(&self) -> WorthQueryApplicationInboundOccurrences<'_, Schema> {
        self.graph_runtime().inbound_occurrences()
    }
}
