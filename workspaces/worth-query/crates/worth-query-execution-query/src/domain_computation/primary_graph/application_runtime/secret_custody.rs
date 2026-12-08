use std::sync::Arc;

use worth_foundational::facade::{HomeIdentity, KeyManagementProvider};

use super::WorthQueryPrimaryGraphApplicationRuntimeInner;

/// A serving Home's stable field-binding namespace and key provider.
pub(super) struct HomeSecretCustody {
    home: HomeIdentity,
    provider: Arc<dyn KeyManagementProvider>,
}

impl<S> WorthQueryPrimaryGraphApplicationRuntimeInner<S> {
    pub fn install_secret_custody(
        &self,
        home: HomeIdentity,
        provider: Arc<dyn KeyManagementProvider>,
    ) {
        assert!(self
            .secrets
            .set(HomeSecretCustody { home, provider })
            .is_ok());
    }

    pub fn secret_custody(&self) -> Option<(HomeIdentity, &Arc<dyn KeyManagementProvider>)> {
        self.secrets
            .get()
            .map(|custody| (custody.home, &custody.provider))
    }
}
