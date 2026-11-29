use super::activation::WorthQueryProductActivationDenial;

/// Construction failed before a Query product runtime became callable.
#[derive(Debug)]
pub struct WorthQueryProductRuntimeInstallationDenial {
    detail: String,
    cause: Option<InstallationCause>,
}

impl WorthQueryProductRuntimeInstallationDenial {
    pub(super) fn new(detail: String) -> Self {
        Self {
            detail,
            cause: None,
        }
    }

    pub(super) fn with_world(
        mut self,
        cause: worth_runtime_world::facade::RuntimeWorldOwnerUnavailable,
    ) -> Self {
        self.cause = Some(InstallationCause::World(cause));
        self
    }

    pub(super) fn with_activation(mut self, cause: WorthQueryProductActivationDenial) -> Self {
        self.cause = Some(InstallationCause::Activation(cause));
        self
    }

    pub fn detail(&self) -> &str {
        &self.detail
    }
}

worth_query_admission::query_denial_report!(WorthQueryProductRuntimeInstallationDenial, _denial => worth_query_admission::query_denial_description!("query.runtime.product_runtime_installation", InvalidInput, "Product runtime installation denied."));

impl std::error::Error for WorthQueryProductRuntimeInstallationDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self.cause.as_ref()? {
            InstallationCause::World(cause) => Some(cause),
            InstallationCause::Activation(cause) => Some(cause),
        }
    }
}

#[derive(Debug)]
enum InstallationCause {
    World(worth_runtime_world::facade::RuntimeWorldOwnerUnavailable),
    Activation(WorthQueryProductActivationDenial),
}
