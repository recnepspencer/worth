mod advancement;
mod application_custody;
pub(crate) use application_custody::BankApplicationCustody;
pub use application_custody::BankWorkflowHome;
mod home;
pub use home::{
    bank_application_home, bank_assessed_payments_home, open_bank_application_home,
    open_bank_application_home_with_transport, BankApplicationHomeRequest, BankHomeOpenRefused,
    BankHomeRuntime,
};
mod workflow_binding;
use std::collections::BTreeSet;
pub use workflow_binding::BankIdentityRuntimeWorkflowBinding;

#[path = "identity_runtime/certification_controls.rs"]
mod certification_controls;
#[path = "identity_runtime/installation.rs"]
mod installation;
pub use installation::install_payment_workflow_spec;
pub(crate) mod application_limits;

use bank_domain::estate::BankEstateWorld;
use bank_domain::model::BankPrincipalId;
use bank_domain::proposals::BankSnapshot;
use bank_domain::schema::{
    ApprovedBusinessPaymentWorkflow, BankPrincipalBinding, BankPrincipalIdBinding, BankSchema,
    ExternalPrincipalMapping, Principal,
};
use worth_query_host::facade::admission::authenticated_principal::{
    WorthQueryAuthenticatedExternalPrincipal, WorthQueryAuthenticationAdapter,
    WorthQueryAuthenticationAudience, WorthQueryAuthenticationMethod,
    WorthQueryLocalProcessPrincipal, WorthQueryRequestScope,
};
use worth_query_host::facade::application_entry::{
    WorthQueryApplicationRequest, WorthQueryApplicationRequestExt,
};
use worth_query_host::facade::application_installation::{
    WorthQueryProgramApplicationRuntime, WorthQueryWorkflowApplicationRuntime,
};
use worth_query_host::facade::declaration::application_schema::{
    ApplicationOperationMarkerIdentity, ApplicationOperationRef, ApplicationStructuredValueBinding,
};
use worth_query_host::facade::domain::{
    WorthQueryInstalledAftermathContract, WorthQueryInstalledPrincipalBinding,
};
use worth_query_host::facade::primary_graph::{
    WorthQueryApplicationInvariantProjectionAuthority, WorthQueryPrimaryGraphApplicationRuntime,
    WorthQueryPrincipalResolutionMode, WorthQueryRuntimeClock,
};

use crate::application_definition::BankApplication;
use crate::approval_authentication::BankApprovalAuthenticationOwner;

use crate::error::{
    BankAuthenticationBoundaryBuildError, BankIdentityRuntimeBuildError,
    BankPrincipalAdmissionError, BankWorldSeedDenial,
};
use crate::principal_seed::{BankPrincipalSeed, PreparedBankPrincipalSeed};
use crate::{
    BankApplicationQueryDenial, BankApprovalAuthenticationConfiguration,
    BankAuthenticatedPrincipal, BankAuthenticationBoundary, BankBusinessOwnerSeed,
    BankEmployeeAssignmentSeed, BankPreviewSession, BankWorldSeed,
};

pub struct BankAuthenticationConfiguration {
    audience: WorthQueryAuthenticationAudience,
    method: WorthQueryAuthenticationMethod,
}

impl BankAuthenticationConfiguration {
    pub const fn new(
        audience: WorthQueryAuthenticationAudience,
        method: WorthQueryAuthenticationMethod,
    ) -> Self {
        Self { audience, method }
    }
}

type InstalledBankPrincipalBinding = WorthQueryInstalledPrincipalBinding<
    BankSchema,
    BankPrincipalBinding,
    ExternalPrincipalMapping,
    Principal,
    BankPrincipalId,
    BankPrincipalIdBinding,
>;

pub struct BankIdentityRuntime {
    runtime: BankApplicationCustody,
    binding: InstalledBankPrincipalBinding,
    invariant_projection:
        std::sync::Arc<WorthQueryApplicationInvariantProjectionAuthority<BankSchema>>,
    approval_authentication: BankApprovalAuthenticationOwner,
    account_index_work:
        std::sync::Arc<crate::application_definition::current_accounts::AccountIndexWork>,
}

impl BankIdentityRuntime {
    pub fn approved_business_payment<'runtime, 'principal, 'scope>(
        &'runtime self,
        principal: &'principal BankAuthenticatedPrincipal,
        scope: &'scope WorthQueryRequestScope,
    ) -> crate::BankApprovedPaymentWorkflow<'runtime, 'principal, 'scope> {
        crate::BankApprovedPaymentWorkflow::new(self, principal, scope)
    }

    pub(crate) fn approved_payment_workflow_runtime(&self) -> &BankApplicationCustody {
        &self.runtime
    }

    /// The installed Bank vocabulary used to readmit portable payment workflow
    /// definitions before they can be bound or published.
    pub fn approved_payment_workflow_spec(
        &self,
    ) -> &worth_query_host::facade::domain::WorthQueryInstalledApplicationWorkflowSpec<
        BankSchema,
        ApprovedBusinessPaymentWorkflow,
    > {
        self.runtime.workflow_spec()
    }

    pub(crate) const fn approval_authentication(&self) -> &BankApprovalAuthenticationOwner {
        &self.approval_authentication
    }

    pub(crate) fn application_program(
        &self,
    ) -> &WorthQueryProgramApplicationRuntime<BankSchema, BankApplication> {
        self.runtime.program_runtime()
    }

    /// The shared clock of this Bank installation.
    pub fn request_clock(
        &self,
    ) -> &worth_query_host::facade::admission::authenticated_principal::WorthQueryAdmissionClock
    {
        self.application_runtime().runtime_clock().admission_clock()
    }

    pub fn request<'application, 'principal, 'scope>(
        &'application self,
        principal: &'principal BankAuthenticatedPrincipal,
        scope: &'scope WorthQueryRequestScope,
    ) -> WorthQueryApplicationRequest<'application, 'principal, 'scope, BankSchema> {
        self.application_program()
            .request(principal.external(), scope)
    }

    /// A request on `branch`, or on the serving branch when none is named. An
    /// operation admitted on a branch advances only under a request on it.
    pub fn request_on<'application, 'principal, 'scope>(
        &'application self,
        principal: &'principal BankAuthenticatedPrincipal,
        scope: &'scope WorthQueryRequestScope,
        branch: Option<worth_query_host::facade::product::WorthQueryProductBranch>,
    ) -> WorthQueryApplicationRequest<'application, 'principal, 'scope, BankSchema> {
        let request = self.request(principal, scope);
        match branch {
            Some(branch) => request.on_branch(branch),
            None => request,
        }
    }

    pub fn install(
        seeds: impl IntoIterator<Item = BankPrincipalSeed>,
    ) -> Result<Self, BankIdentityRuntimeBuildError> {
        let seeds = prepare_seeds(seeds)?;
        installation::install_prepared(
            seeds,
            None,
            installation::BankAuthorizationTimeInstallation::System,
            BankApprovalAuthenticationConfiguration::denying(),
        )
    }

    pub fn install_world(seed: BankWorldSeed) -> Result<Self, BankIdentityRuntimeBuildError> {
        let (principals, world) = prepare_world(seed)?;
        installation::install_prepared(
            principals,
            Some(world),
            installation::BankAuthorizationTimeInstallation::System,
            BankApprovalAuthenticationConfiguration::denying(),
        )
    }

    /// Installs the host's trusted approval factor for the payment workflow.
    pub fn install_world_with_approval_authentication(
        seed: BankWorldSeed,
        approval_authentication: BankApprovalAuthenticationConfiguration,
    ) -> Result<Self, BankIdentityRuntimeBuildError> {
        let (principals, world) = prepare_world(seed)?;
        installation::install_prepared(
            principals,
            Some(world),
            installation::BankAuthorizationTimeInstallation::System,
            approval_authentication,
        )
    }

    /// Installs a world with one runtime-lifetime authorization-time source.
    ///
    /// The source is an external mechanism rather than Bank or Query
    /// authority. Operation callers cannot replace it or provide samples.
    pub fn install_world_with_authorization_time_source(
        seed: BankWorldSeed,
        source: impl Into<WorthQueryRuntimeClock>,
    ) -> Result<Self, BankIdentityRuntimeBuildError> {
        let (principals, world) = prepare_world(seed)?;
        installation::install_prepared(
            principals,
            Some(world),
            installation::BankAuthorizationTimeInstallation::Installed(source.into()),
            BankApprovalAuthenticationConfiguration::denying(),
        )
    }

    pub fn admit_authentication_adapter<Adapter: WorthQueryAuthenticationAdapter>(
        &self,
        configuration: BankAuthenticationConfiguration,
        adapter: Adapter,
    ) -> Result<BankAuthenticationBoundary<Adapter>, BankAuthenticationBoundaryBuildError> {
        home::admit_authentication_adapter(self.application_runtime(), configuration, adapter)
    }

    pub async fn authenticate_with<Adapter: WorthQueryAuthenticationAdapter>(
        &self,
        authentication: &BankAuthenticationBoundary<Adapter>,
        credential: Adapter::Credential,
        scope: &WorthQueryRequestScope,
    ) -> Result<BankAuthenticatedPrincipal, BankPrincipalAdmissionError> {
        home::authenticate_with(
            self.application_runtime(),
            &self.binding,
            authentication,
            credential,
            scope,
        )
        .await
    }

    /// Authenticates an admitted local process principal on the calling thread
    /// and resolves it to its installed Bank principal.
    pub fn authenticate_local(
        &self,
        authentication: &BankAuthenticationBoundary<WorthQueryLocalProcessPrincipal>,
        scope: &WorthQueryRequestScope,
    ) -> Result<BankAuthenticatedPrincipal, BankPrincipalAdmissionError> {
        home::authenticate_local(
            self.application_runtime(),
            &self.binding,
            authentication,
            scope,
        )
    }

    pub fn validate(
        &self,

        principal: &BankAuthenticatedPrincipal,
        scope: &WorthQueryRequestScope,
    ) -> Result<(), BankPrincipalAdmissionError> {
        self.application_runtime()
            .with_application_advancement(scope, |phase| {
                self.select_current_product(&phase)
                    .map_err(BankPrincipalAdmissionError::ProductSelection)?
                    .validate_authenticated_principal(&phase, principal.query(), scope)
                    .map_err(BankPrincipalAdmissionError::Resolution)
            })
            .map_err(BankPrincipalAdmissionError::ExecutionRequest)?
    }

    pub fn mapped_principal_count(&self) -> usize {
        self.application_runtime()
            .publication()
            .principal_binding_count()
    }

    pub fn open_preview(
        &self,
        request: &WorthQueryRequestScope,
    ) -> Result<BankPreviewSession, BankApplicationQueryDenial> {
        self.application_runtime()
            .with_application_advancement(request, |phase| {
                BankPreviewSession::open(&phase, self.application_runtime(), request)
            })
            .map_err(BankApplicationQueryDenial::ExecutionRequest)?
    }

    pub(crate) fn application_runtime(
        &self,
    ) -> &WorthQueryPrimaryGraphApplicationRuntime<BankSchema> {
        self.runtime.program_runtime().runtime()
    }

    /// Installed aftermath from the live bank schema — integration tests only.
    #[doc(hidden)]
    pub fn installed_operation_aftermath<Operation, Input>(
        &self,
        operation: ApplicationOperationRef<BankSchema, Operation, Input>,
    ) -> WorthQueryInstalledAftermathContract
    where
        Operation: ApplicationOperationMarkerIdentity<BankSchema> + 'static,
        Operation::InputBinding: ApplicationStructuredValueBinding<Value = Input>,
        Input: 'static,
    {
        self.application_runtime()
            .installed_schema()
            .installed_operation(operation)
            .expect("operation installed")
            .contracts()
            .aftermath()
            .expect("aftermath declared")
            .clone()
    }

    pub(crate) fn invariant_projection(
        &self,
    ) -> &WorthQueryApplicationInvariantProjectionAuthority<BankSchema> {
        &self.invariant_projection
    }

    pub(crate) fn retain_invariant_projection(
        &self,
    ) -> std::sync::Arc<WorthQueryApplicationInvariantProjectionAuthority<BankSchema>> {
        std::sync::Arc::clone(&self.invariant_projection)
    }
}

struct BankGraphSeed {
    snapshot: BankSnapshot,
    owners: Vec<BankBusinessOwnerSeed>,
    employees: Vec<BankEmployeeAssignmentSeed>,
    estate: Option<BankEstateWorld>,
    deployment_grants: Vec<crate::BankProgramDeploymentGrantSeed>,
    governing_institution: Option<bank_domain::model::InstitutionId>,
    #[cfg(test)]
    execution_policy: Option<worth_foundational::ExecutionRequestPolicy>,
}

fn prepare_world(
    seed: BankWorldSeed,
) -> Result<(Vec<PreparedBankPrincipalSeed>, BankGraphSeed), BankIdentityRuntimeBuildError> {
    #[cfg(test)]
    let execution_policy = seed.execution_policy;
    let governing_institution = seed.governing_institution_override();
    let (snapshot, principals, owners, employees, estate, deployment_grants) = seed.into_parts();
    let principals = prepare_seeds(principals)?;
    validate_world_principals(&snapshot, &principals)?;
    let graph = BankGraphSeed {
        snapshot,
        owners,
        employees,
        estate,
        deployment_grants,
        governing_institution,
        #[cfg(test)]
        execution_policy,
    };
    Ok((principals, graph))
}

fn prepare_seeds(
    seeds: impl IntoIterator<Item = BankPrincipalSeed>,
) -> Result<Vec<PreparedBankPrincipalSeed>, BankIdentityRuntimeBuildError> {
    seeds
        .into_iter()
        .map(|seed| {
            let seed = seed
                .prepare()
                .map_err(BankIdentityRuntimeBuildError::PrincipalKey)?;
            if seed.principal_id == bank_domain::schema::RAIL_COMPLETION_PRINCIPAL
                || seed.external_identity == crate::inbound_completion::rail_completion_principal()
            {
                return Err(BankIdentityRuntimeBuildError::WorldSeed(
                    BankWorldSeedDenial::ReservedRailPrincipal,
                ));
            }
            Ok(seed)
        })
        .collect()
}

fn validate_world_principals(
    snapshot: &BankSnapshot,
    principals: &[PreparedBankPrincipalSeed],
) -> Result<(), BankIdentityRuntimeBuildError> {
    let expected = snapshot.principals().collect::<BTreeSet<_>>();
    let supplied = principals
        .iter()
        .map(|principal| principal.principal_id)
        .collect::<BTreeSet<_>>();
    if expected == supplied && supplied.len() == principals.len() {
        Ok(())
    } else {
        Err(BankIdentityRuntimeBuildError::WorldSeed(
            BankWorldSeedDenial::PrincipalSetMismatch,
        ))
    }
}
