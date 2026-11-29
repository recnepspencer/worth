/// Construction failed before a Query product runtime became callable.
#[derive(Debug)]
pub struct WorthQueryProductRuntimeInstallationDenial {
    detail: String,
    world: Option<worth_runtime_world::facade::RuntimeWorldOwnerUnavailable>,
}

impl WorthQueryProductRuntimeInstallationDenial {
    pub(super) fn new(detail: String) -> Self {
        Self {
            detail,
            world: None,
        }
    }

    pub(super) fn with_world(
        mut self,
        cause: worth_runtime_world::facade::RuntimeWorldOwnerUnavailable,
    ) -> Self {
        self.world = Some(cause);
        self
    }

    pub fn detail(&self) -> &str {
        &self.detail
    }
}

worth_query_admission::query_denial_report!(WorthQueryProductRuntimeInstallationDenial, _denial => worth_query_admission::query_denial_description!("query.runtime.product_runtime_installation", InvalidInput, "Product runtime installation denied."));

impl std::error::Error for WorthQueryProductRuntimeInstallationDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.world
            .as_ref()
            .map(|cause| cause as &dyn std::error::Error)
    }
}
