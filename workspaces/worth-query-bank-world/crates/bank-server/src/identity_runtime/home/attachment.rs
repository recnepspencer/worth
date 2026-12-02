//! Attach Bank command and workflow owners to the actual fresh or readmitted Home.
use super::*;
use worth_query_host::facade::{WorthQueryApplicationHome, WorthQueryApplicationHomeOpenRefused};

pub enum BankHomeOpenRefused {
    Preparation(BankIdentityRuntimeBuildError),
    Advancement(worth_query_host::facade::application_contribution::WorthQueryAdvancementDenial),
    Open(Box<WorthQueryApplicationHomeOpenRefused<BankSchema, BankApplication>>),
    Attachment {
        home: Box<WorthQueryApplicationHome<BankSchema, BankApplication>>,
        cause: BankIdentityRuntimeBuildError,
    },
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
    let home = worth_query_host::facade::application_contribution::with_bootstrap_advancement(
        super::super::application_limits::BANK_EXECUTION_POLICY,
        |phase| request.open_in_advancement(&phase),
    )
    .map_err(BankHomeOpenRefused::Advancement)?
    .map_err(|refusal| BankHomeOpenRefused::Open(Box::new(refusal)))?;
    attach(home, index)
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

impl std::fmt::Debug for BankHomeOpenRefused {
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
impl std::fmt::Display for BankHomeOpenRefused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("The Bank Home could not open.")
    }
}
impl std::error::Error for BankHomeOpenRefused {}
