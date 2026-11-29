//! Fund Home retirement without losing the owner on lease refusal.
use super::{
    WorthQueryApplicationHome, WorthQueryApplicationHomeCloseRefused,
    WorthQueryApplicationHomeClosed, WorthQueryApplicationHomeOpenRefused,
    WorthQueryApplicationHomeOpeningCloseRefused, WorthQueryApplicationHomeOpeningClosed,
};
use worth_execution::{
    ExecutionAuthority, ExecutionRequest, ExecutionResourceLease, LeaseDenial, LeaseRequest,
};
use worth_foundational::facade::ExecutionRequestPolicy;
use worth_query_declaration::facade::application_schema::{
    ApplicationSchema, ApplicationSchemaComposition,
};

use crate::session::lease::{
    constrain_against_installed_serial, validate_installed_execution_policy,
};
use std::sync::Arc;
use worth_query_admission::facade::authenticated_principal::{
    WorthQueryCancellationSource, WorthQueryRequestInterruption, WorthQueryRequestScope,
};

/// Funding and stop controls for closing a Home.
pub enum WorthQueryHomeCloseOptions<'request, 'authority> {
    /// Uses an already admitted execution request, including its stop controls.
    Request(ExecutionRequest<'request, 'authority>),
    /// Admits a lease under the Home's installed policy and process authority.
    Policy {
        policy: ExecutionRequestPolicy,
        scope: Option<&'request WorthQueryRequestScope>,
    },
}

impl<'request, 'authority: 'request> WorthQueryHomeCloseOptions<'request, 'authority> {
    /// The desktop default with a fresh, uncancelled request and no deadline.
    pub const DEFAULT: Self = Self::Policy {
        policy: super::DEFAULT_HOST_EXECUTION_POLICY,
        scope: None,
    };

    pub const fn in_scope(
        policy: ExecutionRequestPolicy,
        scope: &'request WorthQueryRequestScope,
    ) -> Self {
        Self::Policy {
            policy,
            scope: Some(scope),
        }
    }
}

impl<'request, 'authority: 'request> From<&ExecutionRequest<'request, 'authority>>
    for WorthQueryHomeCloseOptions<'request, 'authority>
{
    fn from(request: &ExecutionRequest<'request, 'authority>) -> Self {
        Self::Request(*request)
    }
}

impl From<ExecutionRequestPolicy> for WorthQueryHomeCloseOptions<'_, '_> {
    fn from(policy: ExecutionRequestPolicy) -> Self {
        Self::Policy {
            policy,
            scope: None,
        }
    }
}

/// The installed policy and its process authority can survive World sealing.
#[derive(Clone)]
pub(super) struct HomeCloseFunding {
    pub(super) policy: ExecutionRequestPolicy,
    pub(super) authority: Option<Arc<ExecutionAuthority>>,
}

impl HomeCloseFunding {
    pub(super) fn from_home<Schema: ApplicationSchema, Program>(
        home: &WorthQueryApplicationHome<Schema, Program>,
    ) -> Option<Self> {
        let graph = home.graph_runtime();
        Some(Self {
            policy: graph.installed_execution_policy()?,
            authority: graph.execution_authority_handle(),
        })
    }

    pub(super) fn from_limits(
        limits: &worth_query_execution::facade::application_installation::WorthQueryApplicationLimits,
    ) -> Self {
        let (policy, authority) = limits.execution_funding();
        Self { policy, authority }
    }

    fn admit_lease(
        funding: Option<&Self>,
        request: LeaseRequest,
    ) -> Result<ExecutionResourceLease<'static>, LeaseDenial> {
        funding
            .ok_or(LeaseDenial::NoActiveExecutionScope)?
            .lease(request)
    }

    fn lease(&self, request: LeaseRequest) -> Result<ExecutionResourceLease<'static>, LeaseDenial> {
        validate_installed_execution_policy(request.policy, self.policy)?;
        match &self.authority {
            Some(authority) => authority
                .request_lease(request)
                .map(ExecutionResourceLease::into_owned),
            None => serial_close_lease(request, self.policy),
        }
    }
}

/// A refusal retains the opening owner or the native close continuation.
#[must_use = "a close refusal retains its owner"]
pub enum WorthQueryHomeClosePolicyRefused<Owner, CloseRefused> {
    Admission {
        owner: Box<Owner>,
        cause: LeaseDenial,
    },
    Interrupted {
        owner: Box<Owner>,
        cause: WorthQueryRequestInterruption,
    },
    Close(CloseRefused),
}

impl<Owner, CloseRefused: std::fmt::Debug> std::fmt::Debug
    for WorthQueryHomeClosePolicyRefused<Owner, CloseRefused>
{
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Admission { cause, .. } => {
                formatter.debug_tuple("Admission").field(cause).finish()
            }
            Self::Interrupted { cause, .. } => {
                formatter.debug_tuple("Interrupted").field(cause).finish()
            }
            Self::Close(cause) => formatter.debug_tuple("Close").field(cause).finish(),
        }
    }
}

impl<Schema: ApplicationSchema, Program: 'static> WorthQueryApplicationHome<Schema, Program> {
    /// Closes this Home, keeping its owner or close continuation on refusal.
    /// Reclaim the returned Query custody outside the close's execution request.
    pub fn close_with<'request, 'authority: 'request>(
        self,
        options: impl Into<WorthQueryHomeCloseOptions<'request, 'authority>>,
    ) -> Result<
        WorthQueryApplicationHomeClosed,
        WorthQueryHomeClosePolicyRefused<
            Self,
            WorthQueryApplicationHomeCloseRefused<Schema, Program>,
        >,
    > {
        with_close_options(self, options.into(), Self::request_close_lease, Self::close)
    }

    fn request_close_lease(
        &self,
        request: LeaseRequest,
    ) -> Result<ExecutionResourceLease<'static>, LeaseDenial> {
        HomeCloseFunding::admit_lease(HomeCloseFunding::from_home(self).as_ref(), request)
    }
}

impl<Schema: ApplicationSchema, Program: 'static>
    WorthQueryApplicationHomeCloseRefused<Schema, Program>
{
    /// Continues this Home close using its retained execution funding.
    pub fn try_close_with_policy(
        self,
        policy: ExecutionRequestPolicy,
    ) -> Result<WorthQueryApplicationHomeClosed, WorthQueryHomeClosePolicyRefused<Self, Self>> {
        with_close_options(
            self,
            policy.into(),
            |owner, request| HomeCloseFunding::admit_lease(owner.funding.as_deref(), request),
            Self::try_close,
        )
    }
}

impl<Schema: ApplicationSchemaComposition, Program: 'static>
    WorthQueryApplicationHomeOpenRefused<Schema, Program>
{
    /// Closes the exact Home retained by this refused opening.
    pub fn close<'request, 'authority: 'request>(
        self,
        options: impl Into<WorthQueryHomeCloseOptions<'request, 'authority>>,
    ) -> Result<
        WorthQueryApplicationHomeOpeningClosed,
        WorthQueryHomeClosePolicyRefused<
            Self,
            WorthQueryApplicationHomeOpeningCloseRefused<Schema, Program>,
        >,
    > {
        with_close_options(
            self,
            options.into(),
            |owner, request| HomeCloseFunding::admit_lease(owner.funding.as_deref(), request),
            Self::close_request,
        )
    }
}

impl<Schema: ApplicationSchemaComposition, Program: 'static>
    WorthQueryApplicationHomeOpeningCloseRefused<Schema, Program>
{
    /// Continues this refused-opening close using its retained execution funding.
    pub fn try_close_with_policy(
        self,
        policy: ExecutionRequestPolicy,
    ) -> Result<WorthQueryApplicationHomeOpeningClosed, WorthQueryHomeClosePolicyRefused<Self, Self>>
    {
        with_close_options(
            self,
            policy.into(),
            |owner, request| HomeCloseFunding::admit_lease(owner.funding.as_deref(), request),
            Self::try_close,
        )
    }
}

fn with_close_options<Owner, Closed, CloseRefused>(
    owner: Owner,
    options: WorthQueryHomeCloseOptions<'_, '_>,
    admit: impl FnOnce(&Owner, LeaseRequest) -> Result<ExecutionResourceLease<'static>, LeaseDenial>,
    close: impl FnOnce(Owner, &ExecutionRequest<'_, '_>) -> Result<Closed, CloseRefused>,
) -> Result<Closed, WorthQueryHomeClosePolicyRefused<Owner, CloseRefused>> {
    use WorthQueryHomeClosePolicyRefused as Refused;
    let (policy, scope) = match options {
        WorthQueryHomeCloseOptions::Request(request) => {
            return close(owner, &request).map_err(Refused::Close);
        }
        WorthQueryHomeCloseOptions::Policy { policy, scope } => (policy, scope),
    };
    if let Some(cause) = scope.and_then(WorthQueryRequestScope::interruption) {
        return Err(Refused::Interrupted {
            owner: Box::new(owner),
            cause,
        });
    }
    let request = LeaseRequest {
        policy,
        cancellation: scope.map_or_else(
            || {
                WorthQueryCancellationSource::new()
                    .token()
                    .execution_token()
            },
            |scope| scope.cancellation().execution_token(),
        ),
        deadline: scope.and_then(WorthQueryRequestScope::deadline),
    };
    let lease = match admit(&owner, request) {
        Ok(lease) => lease,
        Err(cause) => {
            return Err(Refused::Admission {
                owner: Box::new(owner),
                cause,
            })
        }
    };
    close(owner, &ExecutionRequest::leased(&lease)).map_err(Refused::Close)
}

fn serial_close_lease(
    request: LeaseRequest,
    installed: ExecutionRequestPolicy,
) -> Result<ExecutionResourceLease<'static>, LeaseDenial> {
    let policy = constrain_against_installed_serial(request.policy, installed)?;
    ExecutionResourceLease::serial(LeaseRequest { policy, ..request })
}

worth_query_admission::query_denial_report!(
    impl [Owner: 'static, CloseRefused: worth_execution::report::Reportable]
    WorthQueryHomeClosePolicyRefused<Owner, CloseRefused>,
    "query.host.close_policy", "The Home could not close with the request policy.",
    match {
        Self::Admission { cause, .. } => (from cause),
        Self::Interrupted { cause, .. } => (from cause),
        Self::Close(cause) => (from cause),
    }
);
