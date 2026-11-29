use super::{WorthQueryGraphProviderStepDenial, WorthQueryGraphProviderStepDenialKind};
use crate::domain_computation::WorthQueryGraphProviderFailure;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryGraphProviderStepInvocationDisposition {
    Returned,
    Rejected,
    Panicked,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQueryGraphProviderStepFailureEvidence {
    invocation: StepInvocation,
    latched_provider_failure: Option<WorthQueryGraphProviderFailure>,
    governed_denial: Option<WorthQueryGraphProviderStepDenial>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum StepInvocation {
    Returned,
    Rejected(WorthQueryGraphProviderFailure),
    Panicked,
}

impl WorthQueryGraphProviderStepFailureEvidence {
    pub(super) fn returned(
        governed_denial: Option<WorthQueryGraphProviderStepDenial>,
        provider_failure: Option<WorthQueryGraphProviderFailure>,
    ) -> Self {
        Self {
            invocation: StepInvocation::Returned,
            latched_provider_failure: provider_failure,
            governed_denial,
        }
    }

    pub(super) fn rejected(
        failure: WorthQueryGraphProviderFailure,
        governed_denial: Option<WorthQueryGraphProviderStepDenial>,
        latched_provider_failure: Option<WorthQueryGraphProviderFailure>,
    ) -> Self {
        Self {
            invocation: StepInvocation::Rejected(failure),
            latched_provider_failure,
            governed_denial,
        }
    }

    pub(super) fn panicked(
        governed_denial: Option<WorthQueryGraphProviderStepDenial>,
        provider_failure: Option<WorthQueryGraphProviderFailure>,
    ) -> Self {
        Self {
            invocation: StepInvocation::Panicked,
            latched_provider_failure: provider_failure,
            governed_denial,
        }
    }

    pub const fn invocation(&self) -> WorthQueryGraphProviderStepInvocationDisposition {
        match self.invocation {
            StepInvocation::Returned => WorthQueryGraphProviderStepInvocationDisposition::Returned,
            StepInvocation::Rejected(_) => {
                WorthQueryGraphProviderStepInvocationDisposition::Rejected
            }
            StepInvocation::Panicked => WorthQueryGraphProviderStepInvocationDisposition::Panicked,
        }
    }

    pub fn provider_failure_detail(&self) -> Option<&str> {
        self.invocation_failure_detail()
            .or_else(|| self.latched_provider_failure_detail())
    }

    pub fn invocation_failure_detail(&self) -> Option<&str> {
        match &self.invocation {
            StepInvocation::Rejected(cause) => Some(cause.detail()),
            StepInvocation::Returned | StepInvocation::Panicked => None,
        }
    }

    pub fn latched_provider_failure_detail(&self) -> Option<&str> {
        self.latched_provider_failure
            .as_ref()
            .map(WorthQueryGraphProviderFailure::detail)
    }

    pub const fn governed_denial_kind(&self) -> Option<WorthQueryGraphProviderStepDenialKind> {
        match &self.governed_denial {
            Some(denial) => Some(denial.kind()),
            None => None,
        }
    }

    pub fn governed_denial_detail(&self) -> Option<&str> {
        self.governed_denial
            .as_ref()
            .map(WorthQueryGraphProviderStepDenial::detail)
    }
}
