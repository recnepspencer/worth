use std::sync::Arc;
use worth_foundational::facade::{HomeIdentity, KeyManagementProvider};
use worth_query_declaration::facade::{
    application_program::ApplicationProgramDefinition,
    application_schema::ApplicationSchemaComposition,
};
use worth_query_execution::facade::application_contribution::WorthQueryApplicationContributionTuple;

use super::home_config::WorthQueryHomeConfig;

pub(super) type HomeKeyProvider = Option<Arc<dyn KeyManagementProvider>>;

impl<S, P> WorthQueryHomeConfig<'_, S, P>
where
    S: ApplicationSchemaComposition,
    P: ApplicationProgramDefinition<S>,
    P::Contributions: WorthQueryApplicationContributionTuple<S>,
{
    /// Supplies the key provider required by a schema with secret fields.
    pub fn with_kms_provider(mut self, provider: Arc<dyn KeyManagementProvider>) -> Self {
        self.kms_provider = Some(provider);
        self
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SecretHomeOpenDenial {
    MissingKmsProvider,
    EntropyUnavailable,
}

impl SecretHomeOpenDenial {
    pub(crate) fn summary(self) -> &'static str {
        match self {
            Self::MissingKmsProvider => {
                "Configure HomeConfig::with_kms_provider to open a schema with SecretField columns."
            }
            Self::EntropyUnavailable => {
                "The memory Home could not acquire its secret custody identity."
            }
        }
    }
}

pub(super) fn require_provider(
    declares_secrets: bool,
    provider: Option<&Arc<dyn KeyManagementProvider>>,
) -> Result<(), SecretHomeOpenDenial> {
    if declares_secrets && provider.is_none() {
        return Err(SecretHomeOpenDenial::MissingKmsProvider);
    }
    Ok(())
}

pub(super) fn memory_identity() -> Result<HomeIdentity, SecretHomeOpenDenial> {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes).map_err(|_| SecretHomeOpenDenial::EntropyUnavailable)?;
    HomeIdentity::from_observed_bytes(bytes).map_err(|_| SecretHomeOpenDenial::EntropyUnavailable)
}
