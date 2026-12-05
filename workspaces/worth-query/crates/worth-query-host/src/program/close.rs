//! Program-typed close admission and retained close custody.

use worth_execution::ExecutionRequest;
use worth_foundational::facade::ExecutionRequestPolicy;
use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;
use worth_query_execution::facade::primary_graph::{
    WorthQueryHomeRetirementDenial, WorthQueryHomeRetirementOwner,
};

use crate::application_home::{
    WorthQueryApplicationHomeClosePhase, WorthQueryApplicationHomeCloseRefused,
    WorthQueryApplicationHomeClosed, WorthQueryHomeCloseOptions, WorthQueryHomeClosePolicyRefused,
};

use super::{Home, InstallableProgram};

/// A refused program-typed close: admission and interruption return the Home
/// itself, and a refused close continuation resumes as the same `Home<P>`.
pub type HomeCloseWithRefused<P> = WorthQueryHomeClosePolicyRefused<Home<P>, HomeCloseRefused<P>>;

impl<P: InstallableProgram + 'static> Home<P> {
    /// Close using an admitted request or the installed execution policy.
    ///
    /// ```
    /// #![deny(clippy::wildcard_imports)]
    /// use worth_query_host::{Home, InstallableProgram};
    /// use worth_query_host::facade::{
    ///     primary_graph::{ContentRef, ContentRefId}, WorthQueryHomeCloseOptions,
    /// };
    ///
    /// fn close<P: InstallableProgram + 'static>(
    ///     home: Home<P>,
    /// ) -> Result<(), worth_query_host::HomeCloseWithRefused<P>> {
    ///     let _clock = home.clock();
    ///     home.close_with(WorthQueryHomeCloseOptions::DEFAULT)?.reclaim();
    ///     Ok(())
    /// }
    ///
    /// fn reference_id(reference: ContentRef) -> ContentRefId {
    ///     reference
    /// }
    /// ```
    pub fn close_with<'request, 'authority: 'request>(
        self,
        options: impl Into<WorthQueryHomeCloseOptions<'request, 'authority>>,
    ) -> Result<WorthQueryApplicationHomeClosed, HomeCloseWithRefused<P>> {
        use WorthQueryHomeClosePolicyRefused as Refused;
        self.home
            .close_with(options)
            .map_err(|refused| match refused {
                Refused::Admission { owner, cause } => Refused::Admission {
                    owner: Box::new(Self { home: *owner }),
                    cause,
                },
                Refused::Interrupted { owner, cause } => Refused::Interrupted {
                    owner: Box::new(Self { home: *owner }),
                    cause,
                },
                Refused::Close(cause) => Refused::Close(HomeCloseRefused(cause)),
            })
    }

    /// Fund close from the installed policy under the caller's stop controls.
    pub fn close_with_policy_in_scope(
        self,
        policy: ExecutionRequestPolicy,
        scope: &WorthQueryRequestScope,
    ) -> Result<WorthQueryApplicationHomeClosed, HomeCloseWithRefused<P>> {
        self.close_with(WorthQueryHomeCloseOptions::in_scope(policy, scope))
    }
}

impl<P: InstallableProgram + 'static> HomeCloseWithRefused<P> {
    /// Restore the program-typed Home when no World or Query state was sealed.
    pub fn resume(self) -> Result<Home<P>, Self> {
        match self {
            Self::Admission { owner, .. } | Self::Interrupted { owner, .. } => Ok(*owner),
            Self::Close(refused) => refused.resume().map_err(Self::Close),
        }
    }
}

/// Retained close custody of a program-typed Home.
#[must_use = "a close refusal retains the Home or its close continuation"]
pub struct HomeCloseRefused<P: InstallableProgram>(
    WorthQueryApplicationHomeCloseRefused<P::Schema, P>,
);

impl<P: InstallableProgram + 'static> HomeCloseRefused<P> {
    /// Pre-seal custody restores the same program-typed Home and its service.
    pub fn resume(self) -> Result<Home<P>, Self> {
        self.0.resume().map(|home| Home { home }).map_err(Self)
    }

    /// Continue the retained close under an admitted request.
    pub fn try_close(
        self,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<WorthQueryApplicationHomeClosed, Self> {
        self.0.try_close(request).map_err(Self)
    }

    /// Continue the retained close using its retained execution funding.
    pub fn try_close_with_policy(
        self,
        policy: ExecutionRequestPolicy,
    ) -> Result<WorthQueryApplicationHomeClosed, WorthQueryHomeClosePolicyRefused<Self, Self>> {
        use WorthQueryHomeClosePolicyRefused as Refused;
        self.0
            .try_close_with_policy(policy)
            .map_err(|refused| match refused {
                Refused::Admission { owner, cause } => Refused::Admission {
                    owner: Box::new(Self(*owner)),
                    cause,
                },
                Refused::Interrupted { owner, cause } => Refused::Interrupted {
                    owner: Box::new(Self(*owner)),
                    cause,
                },
                Refused::Close(cause) => Refused::Close(Self(cause)),
            })
    }
}

impl<P: InstallableProgram> HomeCloseRefused<P> {
    pub fn phase(&self) -> WorthQueryApplicationHomeClosePhase {
        self.0.phase()
    }

    pub const fn retained_branch_holder(&self) -> Option<WorthQueryHomeRetirementOwner> {
        self.0.retained_branch_holder()
    }

    pub fn query_denial(&self) -> Option<&WorthQueryHomeRetirementDenial> {
        self.0.query_denial()
    }

    pub fn detail(&self) -> String {
        self.0.detail()
    }

    /// The untyped close continuation, for owners that hold raw Home custody.
    pub fn into_application_refusal(self) -> WorthQueryApplicationHomeCloseRefused<P::Schema, P> {
        self.0
    }
}

impl<P: InstallableProgram> std::fmt::Debug for HomeCloseRefused<P> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(formatter)
    }
}

impl<P: InstallableProgram> crate::facade::WorthQueryUserFacingRefusal for HomeCloseRefused<P> {
    fn user_summary(&self) -> crate::facade::WorthQueryRefusalSummary {
        self.0.user_summary()
    }
}

worth_query_admission::query_denial_report!(
    impl [P: InstallableProgram + 'static] HomeCloseRefused<P>,
    "query.host.program-home.close", "The Home could not close.",
    match { Self(cause) => (from cause) }
);
