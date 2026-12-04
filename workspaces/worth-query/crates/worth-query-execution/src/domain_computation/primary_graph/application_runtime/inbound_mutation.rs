//! Composition of a verified inbound route with its schema-typed mutation.
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

use worth_query_execution_query::facade::domain_computation::primary_graph::application_runtime::inbound_publication::atomic::{
    InboundCompletionPublisher, InboundCompletionRequest, InboundDomainPublication,
};
use worth_query_installation::facade::ApplicationSchema;

use super::WorthQueryPrimaryGraphApplicationRuntime;

type Mutation<Schema> = dyn Fn(
        &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        InboundCompletionRequest<'_, '_>,
    ) -> InboundDomainPublication
    + Send
    + Sync;

pub(crate) struct InstalledInboundMutations<Schema> {
    by_source_operation: Mutex<BTreeMap<String, Arc<Mutation<Schema>>>>,
}

impl<Schema> Default for InstalledInboundMutations<Schema> {
    fn default() -> Self {
        Self {
            by_source_operation: Mutex::new(BTreeMap::new()),
        }
    }
}

impl<Schema: ApplicationSchema> InstalledInboundMutations<Schema> {
    pub(crate) fn bind(
        &self,
        source_operation: &str,
        publish: impl Fn(
                &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
                InboundCompletionRequest<'_, '_>,
            ) -> InboundDomainPublication
            + Send
            + Sync
            + 'static,
    ) {
        self.by_source_operation
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(source_operation.to_owned(), Arc::new(publish));
    }
}

impl<Schema: ApplicationSchema> InboundCompletionPublisher
    for WorthQueryPrimaryGraphApplicationRuntime<Schema>
{
    fn publish(&self, request: InboundCompletionRequest<'_, '_>) -> InboundDomainPublication {
        let mutation = self
            .inbound_mutations
            .by_source_operation
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(request.operation())
            .cloned();
        match mutation {
            Some(publish) => publish(self, request),
            None => InboundDomainPublication::Refused,
        }
    }
}
