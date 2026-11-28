//! Fixed-delay retry policy for a request-response resource.
use super::ApplicationResourceDefinitionDenial;
use core::{num::NonZeroU32, time::Duration};
use worth_foundational::resource_policy::{AsyncResourcePolicies, ResourcePolicyDuration};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct ApplicationResourceFixedDelayRetry {
    pub maximum_attempts: NonZeroU32,
    pub delay: Duration,
}

impl ApplicationResourceFixedDelayRetry {
    pub fn request_response_policies(
        self,
        timeout: Duration,
    ) -> Result<AsyncResourcePolicies, ApplicationResourceDefinitionDenial> {
        use ApplicationResourceDefinitionDenial::InvalidTemporalPolicy;
        let delay =
            ResourcePolicyDuration::try_from(self.delay).map_err(|_| InvalidTemporalPolicy)?;
        let timeout =
            ResourcePolicyDuration::try_from(timeout).map_err(|_| InvalidTemporalPolicy)?;
        let policies = AsyncResourcePolicies::fixed_delay_request_response(
            self.maximum_attempts,
            delay,
            timeout,
        );
        if policies.fixed_delay_archive_profile().is_none() {
            return Err(InvalidTemporalPolicy);
        }
        Ok(policies)
    }
}
