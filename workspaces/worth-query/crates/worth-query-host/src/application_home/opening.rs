//! Route only the actual Store origin into its closed Home recipe.
use super::{refusal::*, request::*, runtime::*};
use worth_proof::{AuthorityMarker, CustodyReadmitted, TransitionSettled};
use worth_query_declaration::facade::{application_program::*, application_schema::*};
use worth_query_execution::facade::{
    application_contribution::{
        WorthQueryApplicationContributionTuple, WorthQueryBootstrapAdvancementPhase,
    },
    application_home_integration::*,
    application_installation::*,
};
use worth_store_application::*;

impl<'authoring, Schema, Program> WorthQueryApplicationHomeRequest<'authoring, Schema, Program>
where
    Schema: ApplicationSchemaComposition,
    Program: ApplicationProgramDefinition<Schema> + 'static,
    Program::Outputs:
        ApplicationProgramOutputsShape<Schema> + WorthQueryApplicationProgramRoots<Schema>,
    Program::Contributions: WorthQueryApplicationContributionTuple<Schema>,
{
    #[inline(never)]
    pub fn open_in_advancement(
        self,
        phase: &WorthQueryBootstrapAdvancementPhase<'_>,
    ) -> Result<
        WorthQueryApplicationHome<Schema, Program>,
        WorthQueryApplicationHomeOpenRefused<Schema, Program>,
    > {
        let funding = super::close_policy::HomeCloseFunding::from_limits(&self.limits);
        worth_execution::run_with_execution_stack(move || {
            self.open_in_advancement_on_execution_stack(phase)
        })
        .map_err(|mut refusal| {
            refusal.funding = Some(Box::new(funding));
            refusal
        })
    }

    #[inline(never)]
    fn open_in_advancement_on_execution_stack(
        self,
        phase: &WorthQueryBootstrapAdvancementPhase<'_>,
    ) -> Result<
        WorthQueryApplicationHome<Schema, Program>,
        WorthQueryApplicationHomeOpenRefused<Schema, Program>,
    > {
        super::secret_custody::require_provider(
            self.declaration.declares_secret_fields(),
            self.kms_provider.as_ref(),
        )
        .map_err(OpenFailure::SecretCustody)?;
        match &self.location {
            WorthQueryApplicationHomeLocation::MemoryOnly => memory::open_memory(self, phase),
            WorthQueryApplicationHomeLocation::Directory(path) => {
                let path = path.clone();
                let opening = preparation::prepare_directory(self, phase)?;
                let home = initialization::initialize_directory(phase, opening)?;
                home.record_directory_path(path);
                Ok(home)
            }
        }
    }
}

mod custody;
pub(super) mod existing;
mod fresh;
mod gesture_recovery;
pub use gesture_recovery::GestureRecoveryDenial;
mod global_relational;
pub use global_relational::GlobalHomeOpenDenial;
pub(super) mod initialization;
mod memory;
mod memory_retention;
pub(super) mod preparation;
mod redo_custody;
pub(super) mod service;
