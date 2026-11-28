use crate::archive_decode_authority::{ArchiveDecodeAuthority, ARCHIVE_DECODE};
use core::time::Duration;
use std::marker::PhantomData;

use crate::application_query::{
    ApplicationQueryBindingReference, ApplicationQueryDisclosureContract,
};
use crate::application_schema::ApplicationSchema;
use crate::portable_identity::WorthQueryPortableTypeIdentity;

use super::{
    ApplicationResourceAuthorization, ApplicationResourceBinding,
    ApplicationResourceFixedDelayRetry, ApplicationResourceLimits,
    ApplicationResourceValueBindingReference,
};

use worth_foundational::resource_policy::AsyncResourcePolicies;

mod validation;

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct WorthQueryPortableApplicationResourceParts {
    pub name: String,
    pub resource_type: WorthQueryPortableTypeIdentity,
    pub provider_role: WorthQueryPortableTypeIdentity,
    pub access: ApplicationQueryBindingReference,
    pub input: ApplicationResourceValueBindingReference,
    pub result: ApplicationResourceValueBindingReference,
    pub failure: ApplicationResourceValueBindingReference,
    pub policies: AsyncResourcePolicies,
    pub limits: ApplicationResourceLimits,
    pub authorization: ApplicationResourceAuthorization,
    pub disclosure: ApplicationQueryDisclosureContract,
}

/// Portable meaning, incapable of reconstructing typed input or live custody.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct ErasedApplicationResourceDefinition {
    parts: WorthQueryPortableApplicationResourceParts,
}

impl ErasedApplicationResourceDefinition {
    pub fn from_untrusted_parts(
        _: ArchiveDecodeAuthority,
        parts: WorthQueryPortableApplicationResourceParts,
    ) -> Self {
        Self { parts }
    }

    pub fn parts(&self) -> &WorthQueryPortableApplicationResourceParts {
        &self.parts
    }

    pub fn validate(&self) -> Result<(), ApplicationResourceDefinitionDenial> {
        validation::validate(&self.parts)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ApplicationResourceDefinitionDenial {
    InvalidIdentity,
    InvalidAccess,
    UnsupportedValueProfile,
    InvalidTemporalPolicy,
    InvalidLimits,
    InvalidAuthorization,
    InvalidDisclosure,
}

pub struct ApplicationResourceDefinition<Schema, Binding> {
    erased: ErasedApplicationResourceDefinition,
    _binding: PhantomData<fn() -> (Schema, Binding)>,
}

impl<Schema: ApplicationSchema, Binding: ApplicationResourceBinding<Schema>>
    ApplicationResourceDefinition<Schema, Binding>
{
    pub fn request_response(
        retry: ApplicationResourceFixedDelayRetry,
        attempt_timeout: Duration,
        limits: ApplicationResourceLimits,
        authorization: ApplicationResourceAuthorization,
        disclosure: ApplicationQueryDisclosureContract,
    ) -> Result<Self, ApplicationResourceDefinitionDenial> {
        let policies = retry.request_response_policies(attempt_timeout)?;
        Self::request_response_with_policies(policies, limits, authorization, disclosure)
    }

    pub fn request_response_with_policies(
        policies: AsyncResourcePolicies,
        limits: ApplicationResourceLimits,
        authorization: ApplicationResourceAuthorization,
        disclosure: ApplicationQueryDisclosureContract,
    ) -> Result<Self, ApplicationResourceDefinitionDenial> {
        use crate::portable_identity::WorthQueryPortableType;
        let erased = ErasedApplicationResourceDefinition::from_untrusted_parts(
            ARCHIVE_DECODE,
            WorthQueryPortableApplicationResourceParts {
                name: Binding::IDENTITY.to_owned(),
                resource_type: Binding::PORTABLE_TYPE_IDENTITY,
                provider_role: Binding::Provider::PORTABLE_TYPE_IDENTITY,
                access: ApplicationQueryBindingReference::of::<Schema, Binding::Access>(),
                input: ApplicationResourceValueBindingReference::of::<Binding::InputBinding>(),
                result: ApplicationResourceValueBindingReference::of::<Binding::ResultBinding>(),
                failure: ApplicationResourceValueBindingReference::of::<Binding::FailureBinding>(),
                policies,
                limits,
                authorization,
                disclosure,
            },
        );
        erased.validate()?;
        Ok(Self {
            erased,
            _binding: PhantomData,
        })
    }
}

impl<Schema, Binding> ApplicationResourceDefinition<Schema, Binding> {
    pub fn policies(&self) -> &AsyncResourcePolicies {
        &self.erased.parts.policies
    }

    pub fn with_policies(
        mut self,
        policies: AsyncResourcePolicies,
    ) -> Result<Self, ApplicationResourceDefinitionDenial> {
        self.erased.parts.policies = policies;
        self.erased.validate()?;
        Ok(self)
    }

    pub fn with_lifecycle(
        mut self,
        policy: worth_foundational::resource_policy::ResourceLifecyclePolicy,
    ) -> Result<Self, ApplicationResourceDefinitionDenial> {
        self.erased.parts.policies.lifecycle = policy;
        self.erased.validate()?;
        Ok(self)
    }

    pub fn with_retry(
        mut self,
        policy: worth_foundational::resource_policy::ResourceRetryPolicy,
    ) -> Result<Self, ApplicationResourceDefinitionDenial> {
        self.erased.parts.policies.retry = policy;
        self.erased.validate()?;
        Ok(self)
    }

    pub fn with_timeout(
        mut self,
        policy: worth_foundational::resource_policy::ResourceTimeoutPolicy,
    ) -> Result<Self, ApplicationResourceDefinitionDenial> {
        self.erased.parts.policies.timeout = policy;
        self.erased.validate()?;
        Ok(self)
    }

    pub fn with_cancellation(
        mut self,
        policy: worth_foundational::resource_policy::ResourceCancellationPolicy,
    ) -> Result<Self, ApplicationResourceDefinitionDenial> {
        self.erased.parts.policies.cancellation = policy;
        self.erased.validate()?;
        Ok(self)
    }

    pub fn with_stale_after(
        mut self,
        policy: worth_foundational::resource_policy::ResourceStaleAfterPolicy,
    ) -> Result<Self, ApplicationResourceDefinitionDenial> {
        self.erased.parts.policies.stale_after = policy;
        self.erased.validate()?;
        Ok(self)
    }

    pub fn with_supersession(
        mut self,
        policy: worth_foundational::resource_policy::ResourceSupersessionPolicy,
    ) -> Result<Self, ApplicationResourceDefinitionDenial> {
        self.erased.parts.policies.supersession = policy;
        self.erased.validate()?;
        Ok(self)
    }

    pub fn with_revalidation(
        mut self,
        policy: worth_foundational::resource_policy::ResourceRevalidationPolicy,
    ) -> Result<Self, ApplicationResourceDefinitionDenial> {
        self.erased.parts.policies.revalidation = policy;
        self.erased.validate()?;
        Ok(self)
    }

    pub fn with_observation(
        mut self,
        policy: worth_foundational::resource_policy::ResourceObservationPolicy,
    ) -> Result<Self, ApplicationResourceDefinitionDenial> {
        self.erased.parts.policies.observation = policy;
        self.erased.validate()?;
        Ok(self)
    }

    pub fn with_output_continuity(
        mut self,
        policy: worth_foundational::resource_policy::ResourceOutputContinuityPolicy,
    ) -> Result<Self, ApplicationResourceDefinitionDenial> {
        self.erased.parts.policies.output_continuity = policy;
        self.erased.validate()?;
        Ok(self)
    }

    pub fn with_retention(
        mut self,
        policy: worth_foundational::resource_policy::ResourceRetentionPolicy,
    ) -> Result<Self, ApplicationResourceDefinitionDenial> {
        self.erased.parts.policies.retention = policy;
        self.erased.validate()?;
        Ok(self)
    }

    pub fn with_diagnostics(
        mut self,
        policy: worth_foundational::resource_policy::ResourceDiagnosticsPolicy,
    ) -> Result<Self, ApplicationResourceDefinitionDenial> {
        self.erased.parts.policies.diagnostics = policy;
        self.erased.validate()?;
        Ok(self)
    }

    pub fn with_replay(
        mut self,
        policy: worth_foundational::resource_policy::ResourceReplayPolicy,
    ) -> Result<Self, ApplicationResourceDefinitionDenial> {
        self.erased.parts.policies.replay = policy;
        self.erased.validate()?;
        Ok(self)
    }

    pub fn into_erased(self) -> ErasedApplicationResourceDefinition {
        self.erased
    }
}
