//! Program-typed close admission and retained close custody.

use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;

use crate::application_home::{
    WorthQueryApplicationHomeCloseRefused, WorthQueryApplicationHomeClosed,
    WorthQueryHomeCloseOptions, WorthQueryHomeClosePolicyRefused,
};

use super::{Home, InstallableProgram};

impl<P: InstallableProgram + 'static> Home<P> {
    /// Close using an admitted request or the installed execution policy.
    pub fn close_with<'request, 'authority: 'request>(
        self,
        options: impl Into<WorthQueryHomeCloseOptions<'request, 'authority>>,
    ) -> Result<
        WorthQueryApplicationHomeClosed,
        WorthQueryHomeClosePolicyRefused<Self, WorthQueryApplicationHomeCloseRefused<P::Schema, P>>,
    > {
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
                Refused::Close(cause) => Refused::Close(cause),
            })
    }

    /// Fund close from the installed policy under the caller's stop controls.
    pub fn close_with_policy_in_scope(
        self,
        policy: worth_foundational::facade::ExecutionRequestPolicy,
        scope: &WorthQueryRequestScope,
    ) -> Result<
        WorthQueryApplicationHomeClosed,
        WorthQueryHomeClosePolicyRefused<Self, WorthQueryApplicationHomeCloseRefused<P::Schema, P>>,
    > {
        self.close_with(WorthQueryHomeCloseOptions::in_scope(policy, scope))
    }
}
