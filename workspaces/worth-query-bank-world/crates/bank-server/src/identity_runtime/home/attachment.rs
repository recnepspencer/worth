//! Attach Bank command and workflow owners to the actual fresh or readmitted Home.
use super::*;
use worth_query_host::facade::{
    application_contribution::WorthQueryBootstrapAdvancementPhase,
    declaration::application_program::ApplicationProgramDefinition, WorthQueryApplicationHome,
    WorthQueryApplicationHomeOpenRefused, WorthQueryApplicationHomeRequest,
    WorthQueryHomeOpenDisposition,
};

pub enum BankHomeOpenRefused<Program = BankApplication> {
    Preparation(BankIdentityRuntimeBuildError),
    Advancement(worth_query_host::facade::application_contribution::WorthQueryAdvancementDenial),
    Open(Box<WorthQueryApplicationHomeOpenRefused<BankSchema, Program>>),
    Attachment {
        home: Box<WorthQueryApplicationHome<BankSchema, Program>>,
        cause: BankIdentityRuntimeBuildError,
    },
}

/// A Bank Home open request that enforces stored governing-institution
/// verification on every Directory reopen before returning a usable Home.
pub struct BankApplicationHomeRequest<Program = BankApplication>
where
    Program: ApplicationProgramDefinition<BankSchema>,
    Program::Contributions:
        worth_query_host::facade::application_contribution::WorthQueryApplicationContributionTuple<
            BankSchema,
        >,
{
    request: WorthQueryApplicationHomeRequest<'static, BankSchema, Program>,
    installed_institution: Option<bank_domain::model::InstitutionId>,
}

impl<Program> BankApplicationHomeRequest<Program>
where
    Program: ApplicationProgramDefinition<BankSchema>,
    Program::Contributions:
        worth_query_host::facade::application_contribution::WorthQueryApplicationContributionTuple<
            BankSchema,
        >,
{
    pub(super) fn new(
        request: WorthQueryApplicationHomeRequest<'static, BankSchema, Program>,
        installed_institution: Option<bank_domain::model::InstitutionId>,
    ) -> Self {
        Self {
            request,
            installed_institution,
        }
    }

    /// Attaches an external-effect transport before opening and custody readmission.
    pub fn with_external_effect_transport(
        mut self,
        transport: std::sync::Arc<
            dyn worth_query_host::facade::primary_graph::WorthQueryExternalEffectTransport,
        >,
    ) -> Self {
        self.request = self.request.with_external_effect_transport(transport);
        self
    }

    /// Opens the Bank Home under `phase` and verifies that any bound governing
    /// institution matches the persisted Directory institution before returning.
    pub fn open_in_advancement(
        self,
        phase: &WorthQueryBootstrapAdvancementPhase<'_>,
    ) -> Result<WorthQueryApplicationHome<BankSchema, Program>, BankHomeOpenRefused<Program>>
    where
        Program: ApplicationProgramDefinition<BankSchema> + 'static,
        Program::Outputs: worth_query_host::facade::declaration::application_program::ApplicationProgramOutputsShape<BankSchema>
            + worth_query_host::facade::application_installation::WorthQueryApplicationProgramRoots<BankSchema>,
        Program::Contributions: worth_query_host::facade::application_contribution::WorthQueryApplicationContributionTuple<BankSchema>,
{
        let home = match self.request.open_in_advancement(phase) {
            Ok(home) => home,
            Err(refusal) => return Err(BankHomeOpenRefused::Open(Box::new(refusal))),
        };
        if let Some(configured) = self.installed_institution
            && matches!(
                home.open_disposition(),
                WorthQueryHomeOpenDisposition::Opened
            )
        {
            let institutions = read_stored_institutions(&home, phase);
            if let Err(denial) = verify_reopened_governing_institution(configured, institutions) {
                return Err(close_in_phase_and_refuse(home, phase, denial));
            }
        }
        Ok(home)
    }

    /// Opens the Bank Home under Bank's bootstrap execution policy, enforcing
    /// stored governing-institution verification before returning.
    pub fn open(
        self,
    ) -> Result<WorthQueryApplicationHome<BankSchema, Program>, BankHomeOpenRefused<Program>>
    where
        Program: ApplicationProgramDefinition<BankSchema> + 'static,
        Program::Outputs: worth_query_host::facade::declaration::application_program::ApplicationProgramOutputsShape<BankSchema>
            + worth_query_host::facade::application_installation::WorthQueryApplicationProgramRoots<BankSchema>,
        Program::Contributions: worth_query_host::facade::application_contribution::WorthQueryApplicationContributionTuple<BankSchema>,
{
        worth_query_host::facade::application_contribution::with_bootstrap_advancement(
            super::super::application_limits::BANK_EXECUTION_POLICY,
            |phase| self.open_in_advancement(&phase),
        )
        .map_err(BankHomeOpenRefused::Advancement)?
    }
}

/// The same recipe opens a fresh or existing Home. Only Home may invoke its seed.
pub fn open_bank_application_home(
    location: WorthQueryApplicationHomeLocation,
    seed: BankWorldSeed,
) -> Result<BankIdentityRuntime, BankHomeOpenRefused> {
    open_bank_application_home_with_transport(location, seed, None)
}

/// Opens a fresh or existing Bank Home with an optional external-effect
/// transport attached to the Home request before opening finishes.
pub fn open_bank_application_home_with_transport(
    location: WorthQueryApplicationHomeLocation,
    seed: BankWorldSeed,
    transport: Option<
        std::sync::Arc<
            dyn worth_query_host::facade::primary_graph::WorthQueryExternalEffectTransport,
        >,
    >,
) -> Result<BankIdentityRuntime, BankHomeOpenRefused> {
    let index = std::sync::Arc::new(
        crate::application_definition::current_accounts::AccountIndexWork::default(),
    );
    let mut request = bank_application_home_with_index(location, seed, index.clone())
        .map_err(BankHomeOpenRefused::Preparation)?;
    if let Some(transport) = transport {
        request = request.with_external_effect_transport(transport);
    }
    let home = request.open()?;
    attach(home, index)
}

fn read_stored_institutions<Program>(
    home: &WorthQueryApplicationHome<BankSchema, Program>,
    phase: &WorthQueryBootstrapAdvancementPhase<'_>,
) -> Result<Vec<bank_domain::model::InstitutionId>, BankIdentityRuntimeBuildError>
where
    Program: ApplicationProgramDefinition<BankSchema> + 'static,
{
    use bank_domain::schema::{
        AccountRecords, Institution, InstitutionIdentity, InstitutionIdentityField,
    };
    use worth_query_decl::facade::application_schema::fragment::{select_field, RecordSelection};
    let projection = home.retain_invariant_projection_authority();
    let execution = phase.execution_request();
    let snapshot = home
        .runtime()
        .runtime()
        .with_bootstrap_handed_off_advancement(phase, false, |advancement| {
            projection.snapshot(&advancement)
        })
        .map_err(BankIdentityRuntimeBuildError::BootstrapAdvancement)?
        .map_err(|_| {
            BankIdentityRuntimeBuildError::WorldSeed(
                BankWorldSeedDenial::GoverningInstitutionMismatch,
            )
        })?;
    let entities = snapshot
        .entities(&execution, Institution::reference())
        .map_err(|_| {
            BankIdentityRuntimeBuildError::WorldSeed(
                BankWorldSeedDenial::GoverningInstitutionMismatch,
            )
        })?;
    let field = select_field::<_, _, _, <InstitutionIdentityField as RecordSelection>::Value, _, _>(
        AccountRecords,
        Institution,
        InstitutionIdentity,
        "InstitutionIdentityField",
    );
    let mut institutions = Vec::with_capacity(entities.len());
    for entity in &entities {
        if let Some(id) = snapshot.field(&execution, entity, field).map_err(|_| {
            BankIdentityRuntimeBuildError::WorldSeed(
                BankWorldSeedDenial::GoverningInstitutionMismatch,
            )
        })? {
            institutions.push(id);
        }
    }
    Ok(institutions)
}

fn verify_reopened_governing_institution(
    configured: bank_domain::model::InstitutionId,
    stored: Result<Vec<bank_domain::model::InstitutionId>, BankIdentityRuntimeBuildError>,
) -> Result<(), BankIdentityRuntimeBuildError> {
    let institutions = stored?;
    if institutions.as_slice() == [configured] {
        Ok(())
    } else {
        Err(BankIdentityRuntimeBuildError::WorldSeed(
            BankWorldSeedDenial::GoverningInstitutionMismatch,
        ))
    }
}

fn close_in_phase_and_refuse<Program: 'static>(
    home: WorthQueryApplicationHome<BankSchema, Program>,
    phase: &WorthQueryBootstrapAdvancementPhase<'_>,
    cause: BankIdentityRuntimeBuildError,
) -> BankHomeOpenRefused<Program> {
    if let Ok(closed) = home.close(&phase.execution_request()) {
        closed.reclaim();
    }
    BankHomeOpenRefused::Preparation(cause)
}

fn attach(
    home: WorthQueryApplicationHome<BankSchema, BankApplication>,
    index: std::sync::Arc<crate::application_definition::current_accounts::AccountIndexWork>,
) -> Result<BankIdentityRuntime, BankHomeOpenRefused> {
    let prepared = (|| {
        let program = home.runtime();
        let schema = program.runtime().installed_schema();
        let binding = installation::resolve_installed_principal_binding(program.runtime())?;
        let approval = crate::approval_authentication::install_approval_authentication(
            schema,
            BankApprovalAuthenticationConfiguration::denying(),
            program.runtime().runtime_clock(),
        )
        .map_err(BankIdentityRuntimeBuildError::WorkflowAuthenticationInstallation)?;
        let workflow =
            installation::install_payment_workflow_spec(schema, program.installed_program())
                .map_err(BankIdentityRuntimeBuildError::WorkflowInstallation)?;
        Ok((binding, approval, workflow))
    })();
    let (binding, approval, workflow) = match prepared {
        Ok(prepared) => prepared,
        Err(cause) => {
            return Err(BankHomeOpenRefused::Attachment {
                home: Box::new(home),
                cause,
            })
        }
    };
    let projection = home.retain_invariant_projection_authority();
    super::super::BankIdentityRuntimeWorkflowBinding::new(
        home, workflow, binding, projection, approval, index,
    )
    .bind()
    .map_err(BankHomeOpenRefused::Preparation)
}

impl<Program> std::fmt::Debug for BankHomeOpenRefused<Program> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Preparation(cause) => f.debug_tuple("Preparation").field(cause).finish(),
            Self::Advancement(cause) => f.debug_tuple("Advancement").field(cause).finish(),
            Self::Open(cause) => f.debug_tuple("Open").field(cause).finish(),
            Self::Attachment { cause, .. } => f
                .debug_struct("Attachment")
                .field("cause", cause)
                .finish_non_exhaustive(),
        }
    }
}
impl<Program> std::fmt::Display for BankHomeOpenRefused<Program> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("The Bank Home could not open.")
    }
}
impl<Program> std::error::Error for BankHomeOpenRefused<Program> {}
