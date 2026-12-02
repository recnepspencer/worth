//! Bank's command attachment borrows the full generic Home's real program owner.
use super::*;
use crate::BankApplication;
mod attachment;
pub use attachment::{
    open_bank_application_home, open_bank_application_home_with_transport, BankHomeOpenRefused,
};
use worth_query_host::facade::admission::authenticated_principal::WorthQueryAuthenticationAdapterAdmission;
use worth_query_host::facade::{
    WorthQueryApplicationHomeLocation, WorthQueryApplicationHomeRequest,
};

/// Build Bank's full static installation without attaching workflow execution.
/// The generic Home alone owns open/readmission/close/reclaim; seeds apply only
/// to a fresh Home through its existing first-creation initializer.
pub fn bank_application_home(
    location: WorthQueryApplicationHomeLocation,
    seed: BankWorldSeed,
) -> Result<
    WorthQueryApplicationHomeRequest<'static, BankSchema, BankApplication>,
    BankIdentityRuntimeBuildError,
> {
    bank_application_home_with_index(
        location,
        seed,
        std::sync::Arc::new(
            crate::application_definition::current_accounts::AccountIndexWork::default(),
        ),
    )
    .map(|(request, _)| request)
}

fn bank_application_home_with_index(
    location: WorthQueryApplicationHomeLocation,
    seed: BankWorldSeed,
    index: std::sync::Arc<crate::application_definition::current_accounts::AccountIndexWork>,
) -> Result<
    (
        WorthQueryApplicationHomeRequest<'static, BankSchema, BankApplication>,
        Option<bank_domain::model::InstitutionId>,
    ),
    BankIdentityRuntimeBuildError,
> {
    use crate::application_definition::{
        validated_bank_application, validated_bank_application_p1, validated_bank_application_p2,
    };
    use worth_query_host::facade::application_installation::WorthQueryApplicationProgramRoster;
    let program = validated_bank_application()
        .map_err(BankIdentityRuntimeBuildError::ApplicationProgramValidation)?;
    let successor = validated_bank_application_p1()
        .map_err(BankIdentityRuntimeBuildError::ApplicationProgramValidation)?;
    let successor_p2 = validated_bank_application_p2()
        .map_err(BankIdentityRuntimeBuildError::ApplicationProgramValidation)?;
    let revisions = [
        *program.revision(),
        *successor.revision(),
        *successor_p2.revision(),
    ];
    home_with_program(
        location,
        seed,
        index,
        program,
        WorthQueryApplicationProgramRoster::new()
            .support(successor)
            .support(successor_p2),
        revisions.to_vec(),
    )
}

/// Bank's assessed-rejection composition uses the same genuine Home installation recipe.
pub fn bank_assessed_payments_home(
    location: WorthQueryApplicationHomeLocation,
    seed: BankWorldSeed,
) -> Result<
    WorthQueryApplicationHomeRequest<'static, BankSchema, crate::BankAssessedPaymentsApplication>,
    BankIdentityRuntimeBuildError,
> {
    use worth_query_host::facade::{
        application_installation::WorthQueryApplicationProgramRoster,
        declaration::application_program::ApplicationProgramAuthoring,
    };
    let program =
        ApplicationProgramAuthoring::<BankSchema, crate::BankAssessedPaymentsApplication>::begin()
            .validated_program()
            .map_err(BankIdentityRuntimeBuildError::ApplicationProgramValidation)?;
    let revisions = vec![*program.revision()];
    home_with_program(
        location,
        seed,
        std::sync::Arc::new(
            crate::application_definition::current_accounts::AccountIndexWork::default(),
        ),
        program,
        WorthQueryApplicationProgramRoster::new(),
        revisions,
    )
    .map(|(request, _)| request)
}

fn home_with_program<Program>(
    location: WorthQueryApplicationHomeLocation,
    seed: BankWorldSeed,
    index: std::sync::Arc<crate::application_definition::current_accounts::AccountIndexWork>,
    program: worth_query_host::facade::declaration::application_program::ValidatedApplicationProgram<BankSchema, Program>,
    roster: worth_query_host::facade::application_installation::WorthQueryApplicationProgramRoster<'static, BankSchema>,
    revisions: Vec<worth_query_host::facade::declaration::application_program::ApplicationProgramRevision>,
) -> Result<
    (
        WorthQueryApplicationHomeRequest<'static, BankSchema, Program>,
        Option<bank_domain::model::InstitutionId>,
    ),
    BankIdentityRuntimeBuildError,
>
where Program: worth_query_host::facade::declaration::application_program::ApplicationProgramDefinition<
    BankSchema, Contributions = <BankApplication as worth_query_host::facade::declaration::application_program::ApplicationProgramDefinition<BankSchema>>::Contributions>,
{
    use worth_query_host::facade::application_installation::ApplicationBuildIdentity;
    let (principals, world) = prepare_world(seed)?;
    let declaration =
        worth_query_host::facade::declaration::application_schema::fragment::declare(BankSchema)
            .map_err(|cause| BankIdentityRuntimeBuildError::SchemaDeclaration(Box::new(cause)))?;
    let installed_institution = {
        let mut institutions = world.snapshot.institutions();
        match (
            institutions.next(),
            institutions.next(),
            world.governing_institution,
        ) {
            (Some(one), None, None) => Some(one),
            (Some(one), None, Some(explicit)) if explicit == one => Some(one),
            (None, _, Some(explicit)) => Some(explicit),
            // Empty bootstrap seed without an explicit governing institution,
            // or a multi-institution seed: fail closed with no whole-ledger
            // branch or fork authorization rather than falling back to institution 1.
            (None, _, None) | (Some(_), Some(_), None) => None,
            (Some(_), _, Some(_)) => {
                return Err(BankIdentityRuntimeBuildError::WorldSeed(
                    BankWorldSeedDenial::GoverningInstitutionMismatch,
                ));
            }
        }
    };
    let request = WorthQueryApplicationHomeRequest::new(
        location,
        program,
        roster,
        declaration,
        (index, (), ()),
        ApplicationBuildIdentity::parse(env!("WORTH_IMPLEMENTATION_BUILD_ID"))
            .expect("embedded application build identity"),
        application_limits::bank_application_limits(application_limits::BANK_EXECUTION_POLICY),
        move |_phase, graph, installed| {
            installation::bind_principals(graph, installed, principals)?;
            if world.estate.is_some() {
                installation::bind_rail_completion_principal(graph, installed)?;
            }
            crate::graph_bootstrap::bind_program_deployment_scopes(graph, &revisions)?;
            installation::bind_world_truth(graph, Some(&world))
        },
    );
    let request = match installed_institution {
        Some(institution) => request
            .with_branch_authorization(crate::branching::branch_authorization_for(institution))
            .with_fork_authorization(crate::branching::fork_authorization_for(institution)),
        None => request,
    };
    Ok((request, installed_institution))
}

/// A borrowed Bank command/authentication view; it neither clones nor owns Home.
pub struct BankHomeRuntime<'home, Program = BankApplication>
where
    Program:
        worth_query_host::facade::declaration::application_program::ApplicationProgramDefinition<
            BankSchema,
        >,
{
    runtime: &'home WorthQueryProgramApplicationRuntime<BankSchema, Program>,
    binding: InstalledBankPrincipalBinding,
}
impl<'home, Program> BankHomeRuntime<'home, Program>
where
    Program:
        worth_query_host::facade::declaration::application_program::ApplicationProgramDefinition<
            BankSchema,
        >,
{
    pub fn attach(
        runtime: &'home WorthQueryProgramApplicationRuntime<BankSchema, Program>,
    ) -> Result<Self, BankIdentityRuntimeBuildError> {
        Ok(Self {
            runtime,
            binding: installation::resolve_installed_principal_binding(runtime.runtime())?,
        })
    }
    pub fn runtime(&self) -> &'home WorthQueryProgramApplicationRuntime<BankSchema, Program> {
        self.runtime
    }
    pub fn request<'principal, 'scope>(
        &self,
        principal: &'principal BankAuthenticatedPrincipal,
        scope: &'scope WorthQueryRequestScope,
    ) -> WorthQueryApplicationRequest<'home, 'principal, 'scope, BankSchema> {
        self.runtime.request(principal.external(), scope)
    }
    pub fn admit_authentication_adapter<Adapter: WorthQueryAuthenticationAdapter>(
        &self,
        configuration: BankAuthenticationConfiguration,
        adapter: Adapter,
    ) -> Result<BankAuthenticationBoundary<Adapter>, BankAuthenticationBoundaryBuildError> {
        admit_authentication_adapter(self.runtime.runtime(), configuration, adapter)
    }
    pub async fn authenticate_with<Adapter: WorthQueryAuthenticationAdapter>(
        &self,
        authentication: &BankAuthenticationBoundary<Adapter>,
        credential: Adapter::Credential,
        scope: &WorthQueryRequestScope,
    ) -> Result<BankAuthenticatedPrincipal, BankPrincipalAdmissionError> {
        authenticate_with(
            self.runtime.runtime(),
            &self.binding,
            authentication,
            credential,
            scope,
        )
        .await
    }

    /// Authenticates an admitted local process principal on the calling thread.
    pub fn authenticate_local(
        &self,
        authentication: &BankAuthenticationBoundary<WorthQueryLocalProcessPrincipal>,
        scope: &WorthQueryRequestScope,
    ) -> Result<BankAuthenticatedPrincipal, BankPrincipalAdmissionError> {
        authenticate_local(self.runtime.runtime(), &self.binding, authentication, scope)
    }
}

pub(super) fn admit_authentication_adapter<Adapter>(
    runtime: &WorthQueryPrimaryGraphApplicationRuntime<BankSchema>,
    configuration: BankAuthenticationConfiguration,
    adapter: Adapter,
) -> Result<BankAuthenticationBoundary<Adapter>, BankAuthenticationBoundaryBuildError>
where
    Adapter: WorthQueryAuthenticationAdapter,
{
    worth_query_host::facade::admission::authenticated_principal::admit_authentication_adapter(
        runtime.installed_schema(),
        WorthQueryAuthenticationAdapterAdmission::new(
            configuration.audience,
            configuration.method,
            runtime.runtime_clock().admission_clock().clone(),
        ),
        adapter,
    )
    .map(BankAuthenticationBoundary::new)
    .map_err(BankAuthenticationBoundaryBuildError)
}

pub(super) async fn authenticate_with<Adapter>(
    runtime: &WorthQueryPrimaryGraphApplicationRuntime<BankSchema>,
    binding: &InstalledBankPrincipalBinding,

    authentication: &BankAuthenticationBoundary<Adapter>,
    credential: Adapter::Credential,
    scope: &WorthQueryRequestScope,
) -> Result<BankAuthenticatedPrincipal, BankPrincipalAdmissionError>
where
    Adapter: WorthQueryAuthenticationAdapter,
{
    let external = authentication
        .authenticate(credential, scope)
        .await
        .map_err(BankPrincipalAdmissionError::Authentication)?;
    resolve_principal(runtime, binding, external, scope)
}

pub(super) fn authenticate_local(
    runtime: &WorthQueryPrimaryGraphApplicationRuntime<BankSchema>,
    binding: &InstalledBankPrincipalBinding,
    authentication: &BankAuthenticationBoundary<WorthQueryLocalProcessPrincipal>,
    scope: &WorthQueryRequestScope,
) -> Result<BankAuthenticatedPrincipal, BankPrincipalAdmissionError> {
    let external = authentication
        .authenticate_local(scope)
        .map_err(BankPrincipalAdmissionError::Authentication)?;
    resolve_principal(runtime, binding, external, scope)
}

/// Resolves an authenticated external identity to its installed Bank principal.
fn resolve_principal(
    runtime: &WorthQueryPrimaryGraphApplicationRuntime<BankSchema>,
    binding: &InstalledBankPrincipalBinding,
    external: WorthQueryAuthenticatedExternalPrincipal<BankSchema>,
    scope: &WorthQueryRequestScope,
) -> Result<BankAuthenticatedPrincipal, BankPrincipalAdmissionError> {
    runtime
        .with_application_advancement(scope, |phase| {
            let selected = runtime
                .on_branch(runtime.current_world())
                .select(&phase)
                .map_err(BankPrincipalAdmissionError::ProductSelection)?;
            let query = selected
                .resolve_authenticated_principal(
                    &phase,
                    binding,
                    &external,
                    scope,
                    WorthQueryPrincipalResolutionMode::Ordinary,
                )
                .map_err(BankPrincipalAdmissionError::Resolution)?;
            let principal_id = *query.principal_identity();
            Ok(BankAuthenticatedPrincipal::new(
                principal_id,
                external,
                query,
            ))
        })
        .map_err(BankPrincipalAdmissionError::ExecutionRequest)?
}
