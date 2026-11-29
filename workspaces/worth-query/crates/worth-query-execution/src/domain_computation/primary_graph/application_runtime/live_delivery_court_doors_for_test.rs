//! Inspect the live windows owned by the application's actual Query provider.
use super::WorthQueryPrimaryGraphApplicationRuntime;
use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;
use worth_query_execution_query::facade::ports::ApplicationRuntimeCoreInternalPort as _;
use worth_query_installation::facade::ApplicationSchema;

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    #[doc(hidden)]
    pub fn live_window_count_for_test(&self) -> usize {
        self.inner
            .runtime
            .primary_provider_ref()
            .live_delivery_ref()
            .window_count_for_test()
    }
}
