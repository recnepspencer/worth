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
        let graph = home.primary_graph();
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
    /// Closes this Home using an owned serial lease with the requested budgets.
    pub fn close_with_policy(
        self,
        policy: ExecutionRequestPolicy,
    ) -> Result<
        WorthQueryApplicationHomeClosed,
        WorthQueryHomeClosePolicyRefused<
            Self,
            WorthQueryApplicationHomeCloseRefused<Schema, Program>,
        >,
    > {
        with_close_policy(self, policy, None, Self::request_close_lease, Self::close)
    }

    /// Closes the Home under installed ceilings and this request's stop controls.
    pub fn close_with_policy_in_scope(
        self,
        policy: ExecutionRequestPolicy,
        scope: &WorthQueryRequestScope,
    ) -> Result<
        WorthQueryApplicationHomeClosed,
        WorthQueryHomeClosePolicyRefused<
            Self,
            WorthQueryApplicationHomeCloseRefused<Schema, Program>,
        >,
    > {
        with_close_policy(
            self,
            policy,
            Some(scope),
            Self::request_close_lease,
            Self::close,
        )
    }

    fn request_close_lease(
        &self,
        request: LeaseRequest,
    ) -> Result<ExecutionResourceLease<'static>, LeaseDenial> {
        use worth_query_execution::facade::primary_graph::WorthQueryExecutionLeaseDenial;
        let graph = self.primary_graph();
        let installed = graph
            .installed_execution_policy()
            .ok_or(LeaseDenial::NoActiveExecutionScope)?;
        validate_installed_execution_policy(request.policy, installed)?;
        match graph.request_execution_lease(request.clone()) {
            Ok(lease) => Ok(lease.into_owned()),
            Err(WorthQueryExecutionLeaseDenial::Unavailable) => {
                serial_close_lease(request, installed)
            }
            Err(WorthQueryExecutionLeaseDenial::Lease(denial)) => Err(denial),
        }
    }
}

impl<Schema: ApplicationSchema, Program: 'static>
    WorthQueryApplicationHomeCloseRefused<Schema, Program>
{
    /// Re-admits a serial lease and continues the same Home close.
    pub fn try_close_with_policy(
        self,
        policy: ExecutionRequestPolicy,
    ) -> Result<WorthQueryApplicationHomeClosed, WorthQueryHomeClosePolicyRefused<Self, Self>> {
        with_close_policy(
            self,
            policy,
            None,
            |owner, request| {
                owner
                    .funding
                    .as_deref()
                    .ok_or(LeaseDenial::NoActiveExecutionScope)?
                    .lease(request)
            },
            Self::try_close,
        )
    }
}

impl<Schema: ApplicationSchemaComposition, Program: 'static>
    WorthQueryApplicationHomeOpenRefused<Schema, Program>
{
    /// Closes the exact Home retained by a refused opening under an owned serial lease.
    pub fn close_with_policy(
        self,
        policy: ExecutionRequestPolicy,
    ) -> Result<
        WorthQueryApplicationHomeOpeningClosed,
        WorthQueryHomeClosePolicyRefused<
            Self,
            WorthQueryApplicationHomeOpeningCloseRefused<Schema, Program>,
        >,
    > {
        with_close_policy(
            self,
            policy,
            None,
            |owner, request| {
                owner
                    .funding
                    .as_deref()
                    .ok_or(LeaseDenial::NoActiveExecutionScope)?
                    .lease(request)
            },
            Self::close,
        )
    }
}

impl<Schema: ApplicationSchemaComposition, Program: 'static>
    WorthQueryApplicationHomeOpeningCloseRefused<Schema, Program>
{
    /// Re-admits a serial lease and continues the same refused-opening close.
    pub fn try_close_with_policy(
        self,
        policy: ExecutionRequestPolicy,
    ) -> Result<WorthQueryApplicationHomeOpeningClosed, WorthQueryHomeClosePolicyRefused<Self, Self>>
    {
        with_close_policy(
            self,
            policy,
            None,
            |owner, request| {
                owner
                    .funding
                    .as_deref()
                    .ok_or(LeaseDenial::NoActiveExecutionScope)?
                    .lease(request)
            },
            Self::try_close,
        )
    }
}

fn with_close_policy<Owner, Closed, CloseRefused>(
    owner: Owner,
    policy: ExecutionRequestPolicy,
    scope: Option<&WorthQueryRequestScope>,
    admit: impl FnOnce(&Owner, LeaseRequest) -> Result<ExecutionResourceLease<'static>, LeaseDenial>,
    close: impl FnOnce(Owner, &ExecutionRequest<'_, '_>) -> Result<Closed, CloseRefused>,
) -> Result<Closed, WorthQueryHomeClosePolicyRefused<Owner, CloseRefused>> {
    use WorthQueryHomeClosePolicyRefused as Refused;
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
