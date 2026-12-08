//! A program-typed Home and its ordinary entry points.

use std::borrow::Borrow;
use std::path::PathBuf;

use worth_foundational::facade::ExecutionRequestPolicy;
use worth_query_admission::facade::authenticated_principal::{
    WorthQueryAdmissionClock, WorthQueryAuthenticatedExternalPrincipal,
    WorthQueryLocalProcessPrincipal,
};
use worth_query_declaration::facade::{
    application_program::{ApplicationProgramDefinition, ApplicationProgramOutputsShape},
    application_schema::{
        ApplicationSchema as _, ApplicationSchemaComposition, ApplicationSchemaDeclaration,
    },
};
use worth_query_execution::facade::{
    application_contribution::WorthQueryApplicationContributionTuple,
    application_installation::WorthQueryApplicationProgramRoots,
};
use worth_query_publication::facade::application_entry::WorthQueryApplicationInboundOccurrences;

use crate::application_home::branch_catalog::MergeDenial;
use crate::application_home::{
    HomeBranches, HomeStreams, WorthQueryApplicationHome, WorthQueryDirectoryOpenDenial,
    WorthQueryHomeConfig, WorthQueryHomeOpenDisposition, WorthQueryHomeRetirement,
};
use crate::facade::storage::HomeStorage;

mod checkpoint;
mod close;
mod observation;
mod shared_access;
mod workflow;

pub use close::{HomeCloseRefused, HomeCloseWithRefused};
pub use workflow::HomeWorkflowBindingRefused;

/// Selects the authored schema for the program's ordinary Host entry.
pub trait InstallableProgram: ApplicationProgramDefinition<Self::Schema> {
    type Schema: ApplicationSchemaComposition;

    /// The installed abilities that govern forking a Home of this program. A
    /// program that names none cannot be forked.
    fn fork_authorization(
    ) -> Option<crate::application_home::environment_fork::ForkAuthorization<Self::Schema>> {
        None
    }

    /// The installed abilities that govern the Home's named branches, tags and
    /// their protection. An ability a program does not name is held by nobody.
    fn branch_authorization(
    ) -> Option<crate::application_home::branch_catalog::BranchAuthorization<Self::Schema>> {
        None
    }

    /// The global scope-key record and policy that govern secret rotation.
    fn secret_rotation_authorization(
    ) -> Option<crate::facade::SecretRotationAuthorization<Self::Schema>> {
        None
    }

    /// How each column and relation merges. Those a program does not name fail
    /// on conflict. A Home is not opened with a policy its schema cannot hold.
    fn merge_policies() -> crate::application_home::branch_catalog::MergePolicies<Self::Schema> {
        crate::application_home::branch_catalog::MergePolicies::new()
    }

    /// The outputs derived again once a merge, approval, promotion, pick or revert
    /// settles. One a program does not name is derived when it is next demanded.
    fn merge_recomputation() -> crate::application_home::branch_catalog::MergeRecomputation<Self>
    where
        Self: Sized,
    {
        crate::application_home::branch_catalog::MergeRecomputation::new()
    }
}

pub struct Home<Program: InstallableProgram> {
    home: WorthQueryApplicationHome<Program::Schema, Program>,
}

const _: () = {
    // The bound is checked for every program independently of its marker's
    // auto traits. A Home owns installed meaning, never a program value.
    #[expect(
        dead_code,
        reason = "the signature checks the public auto-trait contract"
    )]
    fn home_is_send_sync<P: InstallableProgram>(home: Home<P>) -> impl Send + Sync {
        home
    }
};

pub type Session<'home, Program> =
    crate::session::WorthQueryHostSession<'home, <Program as InstallableProgram>::Schema, Program>;

impl<P> Home<P>
where
    P: InstallableProgram + 'static,
    P::Outputs:
        ApplicationProgramOutputsShape<P::Schema> + WorthQueryApplicationProgramRoots<P::Schema>,
    P::Contributions: WorthQueryApplicationContributionTuple<P::Schema>,
{
    pub fn open_directory(
        path: impl Into<PathBuf>,
        config: WorthQueryHomeConfig<'_, P::Schema, P>,
    ) -> Result<Self, WorthQueryDirectoryOpenDenial<P::Schema, P>> {
        let config = config
            .checking_merge_policies()
            .with_program_branch_authorization()
            .with_program_fork_authorization();
        WorthQueryApplicationHome::open_directory(path, config).map(|home| Self { home })
    }

    pub fn open_memory(
        config: WorthQueryHomeConfig<'_, P::Schema, P>,
    ) -> Result<Self, WorthQueryDirectoryOpenDenial<P::Schema, P>> {
        let config = config
            .checking_merge_policies()
            .with_program_branch_authorization()
            .with_program_fork_authorization();
        WorthQueryApplicationHome::open_memory(config).map(|home| Self { home })
    }
}

/// Refuses merge policies a program's schema cannot hold.
pub(crate) type MergePolicyCheck<Schema> =
    fn(&ApplicationSchemaDeclaration<Schema>) -> Result<(), MergeDenial>;

pub(crate) fn check_merge_policies<P: InstallableProgram>(
    schema: &ApplicationSchemaDeclaration<P::Schema>,
) -> Result<(), MergeDenial> {
    P::merge_policies().check(schema)
}

pub(crate) fn check_transition_merge_policies<P: InstallableProgram>() -> Result<(), MergeDenial> {
    match P::Schema::declaration() {
        Ok(schema) => check_merge_policies::<P>(&schema),
        // Opening refuses the schema itself.
        Err(_) => Ok(()),
    }
}

impl<P: InstallableProgram> Home<P> {
    /// The admission clock installed with this Home.
    pub fn clock(&self) -> &WorthQueryAdmissionClock {
        self.home.clock()
    }

    pub fn session(
        &self,
        principal: impl Borrow<WorthQueryAuthenticatedExternalPrincipal<P::Schema>>,
    ) -> Session<'_, P> {
        self.home.session(principal)
    }

    /// Authenticate the local process and renew the Session on the installed clock.
    pub fn local_session(
        &self,
        principal: WorthQueryLocalProcessPrincipal,
        clock: &WorthQueryAdmissionClock,
    ) -> Result<Session<'_, P>, crate::facade::WorthQueryLocalSessionDenial> {
        self.home.local_session(principal, clock)
    }

    /// Lend the operator's ability to advance the installed desktop clock.
    /// A Session needs this exact handle to update its Home's time.
    pub fn desktop_clock<Binding>(
        &self,
    ) -> Option<crate::facade::temporal_contribution::WorthQueryDesktopClockHandle<
        crate::session::schedule::BindingClock<P::Schema, Binding>,
    >>
    where
        Binding: worth_query_execution::facade::application_contribution::WorthQueryApplicationConditionalBinding<P::Schema>,
        Binding::Installed: crate::facade::temporal_contribution::WorthQueryDesktopTemporalHomeBinding<P::Schema>,
{
        use crate::facade::temporal_contribution::WorthQueryDesktopTemporalHomeBinding as _;
        self.home
            .graph_runtime()
            .conditional::<Binding>()
            .map(|installed| installed.desktop_clock().clone())
    }

    pub fn open_disposition(&self) -> WorthQueryHomeOpenDisposition {
        self.home.open_disposition()
    }

    /// The branch `session(...)` and `fork_preview(...)` currently target.
    pub fn active_branch(&self) -> worth_query_execution::facade::product::WorthQueryProductBranch {
        self.home.active_branch()
    }

    pub fn storage(&self) -> HomeStorage<'_, P::Schema, P> {
        self.home.storage()
    }

    /// Read-only diagnostics: schema catalog, backing directory and storage health.
    pub fn diagnostics(&self) -> crate::facade::diagnostics::HomeDiagnostics<'_, P> {
        self.home.diagnostics()
    }

    pub fn branches(&self) -> HomeBranches<'_, P::Schema, P> {
        self.home.branches()
    }

    pub fn inbound(&self) -> WorthQueryApplicationInboundOccurrences<'_, P::Schema> {
        self.home.inbound()
    }

    pub fn streams(&self) -> HomeStreams<'_, P::Schema, P> {
        self.home.streams()
    }
}

/// A stopped retirement retains the exact Home or close continuation.
#[must_use = "retry retirement using this original owner"]
pub struct HomeRetirementRefused<P: InstallableProgram> {
    owner: WorthQueryHomeRetirement<P::Schema, P>,
    cause: crate::facade::WorthQueryHomeRetirementStop,
}

impl<P: InstallableProgram + 'static> Home<P> {
    /// Close and reclaim the Home, retaining close custody on refusal.
    pub fn retire(self, policy: ExecutionRequestPolicy) -> Result<(), HomeRetirementRefused<P>> {
        WorthQueryHomeRetirement::new(self.home)
            .try_retire(policy)
            .map_err(|(owner, cause)| HomeRetirementRefused { owner, cause })
    }

    /// Retire, waiting out transient holders with bounded backoff for at
    /// most `timeout`; see [`WorthQueryHomeRetirement::retire_with_backoff`].
    pub fn retire_with_backoff(
        self,
        policy: ExecutionRequestPolicy,
        timeout: std::time::Duration,
    ) -> Result<(), HomeRetirementRefused<P>> {
        WorthQueryHomeRetirement::new(self.home)
            .retire_with_backoff(policy, timeout)
            .map_err(|(owner, cause)| HomeRetirementRefused { owner, cause })
    }
}

impl<P: InstallableProgram + 'static> HomeRetirementRefused<P> {
    pub fn cause(&self) -> &crate::facade::WorthQueryHomeRetirementStop {
        &self.cause
    }

    pub fn retry(self, policy: ExecutionRequestPolicy) -> Result<(), Self> {
        self.owner
            .try_retire(policy)
            .map_err(|(owner, cause)| Self { owner, cause })
    }

    pub fn retry_with_backoff(
        self,
        policy: ExecutionRequestPolicy,
        timeout: std::time::Duration,
    ) -> Result<(), Self> {
        self.owner
            .retire_with_backoff(policy, timeout)
            .map_err(|(owner, cause)| Self { owner, cause })
    }
}

impl<P: InstallableProgram> std::fmt::Debug for HomeRetirementRefused<P> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("HomeRetirementRefused")
            .field(&self.cause)
            .finish()
    }
}

worth_query_admission::query_denial_report!(
    impl [P: InstallableProgram + 'static] HomeRetirementRefused<P>,
    "query.host.program-home.retirement", "The Home could not retire.",
    match { Self { cause, .. } => (from cause) }
);
