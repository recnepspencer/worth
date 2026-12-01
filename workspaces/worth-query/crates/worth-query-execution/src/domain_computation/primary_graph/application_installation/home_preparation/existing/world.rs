//! Existing service consumes one actual selected root and its recovered meaning.
use super::super::world::{HomeWorldAttachmentCustody, QueryHomeWorldAttachmentRefused};
use super::*;
use worth_runtime_world::facade::*;
pub struct QueryExistingHomeWorldAttachmentRefused<Schema: ApplicationSchemaComposition, Program> {
    inner: QueryHomeWorldAttachmentRefused<Schema, Program>,
}
impl<Schema: ApplicationSchemaComposition, Program>
    QueryExistingHomeWorldAttachmentRefused<Schema, Program>
{
    pub fn detail(&self) -> String {
        self.inner.detail()
    }

    /// The typed installation denial when attachment refused before program
    /// assembly; `detail` is only the redacted report summary.
    pub fn installation_denial(&self) -> Option<&WorthQueryPrimaryGraphInstallationDenial> {
        self.inner.installation_denial()
    }
}
impl<Schema, Program> PreparedExistingHomeQueryRuntime<Schema, Program>
where
    Schema: ApplicationSchemaComposition,
    Program: ApplicationProgramDefinition<Schema> + 'static,
    Program::Outputs:
        ApplicationProgramOutputsShape<Schema> + WorthQueryApplicationProgramRoots<Schema>,
{
    pub fn attach_existing_home_world(
        self,
        phase: &super::super::super::super::WorthQueryBootstrapAdvancementPhase<'_>,
        publication_port: RuntimeWorldPublicationPort<(), (), (), (), ()>,
        branch: RuntimeWorldBranchPort,
        observation: RuntimeWorldObservationPort,
        inspection: RuntimeWorldInspectionPort,
        recovery: RuntimeWorldRecoveryPort,
        root: ProductBranchObservation,
        maintenance: std::sync::Arc<dyn crate::domain_computation::execution_runtime::product_world::WorthQueryHomeMaintenance>,
        branch_program_source_owner: std::sync::Arc<worth_proof::InstalledBranchProgramSourceOwner>,
    ) -> Result<
        worth_proof::QueryReadmitted<ReadmittedHomeQueryService<Schema, Program>>,
        QueryExistingHomeWorldAttachmentRefused<Schema, Program>,
    > {
        let publication =
            match super::super::super::super::bootstrap::home_publication::readmission::readmit(
                &self.prepared.bootstrap,
                phase,
                &self.prepared.state.installed,
                &self.prepared.state.support.roster,
                &self.prepared.state.support.initial_revision,
                &root,
                self.prepared.state.transition_installation.as_ref(),
                self.prepared.metadata_readmission_authority.as_ref(),
            ) {
                Ok(publication) => publication,
                Err(cause) => {
                    return Err(QueryExistingHomeWorldAttachmentRefused {
                        inner: QueryHomeWorldAttachmentRefused {
                            custody: Box::new(HomeWorldAttachmentCustody::Prepared {
                                _prepared: self.prepared,
                                _root: root,
                                cause,
                            }),
                        },
                    })
                }
            };
        self.prepared
            .attach_world(
                phase,
                publication,
                publication_port,
                branch,
                observation,
                inspection,
                recovery,
                root,
                maintenance,
                branch_program_source_owner,
            )
            .map_err(|inner| QueryExistingHomeWorldAttachmentRefused { inner })
    }
}
