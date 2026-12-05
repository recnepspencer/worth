//! Consume the original B preparation only with its actual installed receipt.
use super::super::super::super::root::application_publication::ApplicationPublication;
use super::*;
use worth_foundational::facade::HomeProgramTransitionInstallationBinding;
use worth_proof::AdmittedHomeProgramTransitionSuccessor;
use worth_query_execution_lineage::facade::ports::{
    PrimaryGraphIntegrationHandleInternalPort as _, PrimaryGraphInternalPort as _,
};

pub struct QueryHomeTransitionPromotionRefused<Schema: ApplicationSchemaComposition, Program> {
    _target: PreparedHomeTransitionSignalProgram<Schema, Program>,
    _receipt: Box<RelationalInitialSchemaInstallationReceipt>,
    _installation: AdmittedHomeProgramTransitionSuccessor<HomeProgramTransitionInstallationBinding>,
    cause: QueryHomeTransitionPreparationDenial,
}
impl<Schema: ApplicationSchemaComposition, Program>
    QueryHomeTransitionPromotionRefused<Schema, Program>
{
    pub fn reason(&self) -> &QueryHomeTransitionPreparationDenial {
        &self.cause
    }
}
impl<Schema: ApplicationSchemaComposition, Program>
    PreparedHomeTransitionSignalProgram<Schema, Program>
{
    pub fn finish_home_program_transition(
        mut self,
        native: &RelationalRuntime,
        receipt: RelationalInitialSchemaInstallationReceipt,
        installation: AdmittedHomeProgramTransitionSuccessor<
            HomeProgramTransitionInstallationBinding,
        >,
    ) -> Result<
        PreparedExistingHomeSignalProgram<Schema, Program>,
        QueryHomeTransitionPromotionRefused<Schema, Program>,
    > {
        let checked = (|| {
            native
                .admit_installed_home_program_target(&self.contracts, &receipt, &installation)
                .map_err(QueryHomeTransitionPreparationDenial::Native)?;
            let installed = self.program.state.installed.binding_identity();
            let meaning = installation.binding();
            if meaning.successor()
                != [
                    *installed.package_identity(),
                    *installed.schema_identity(),
                    worth_foundational_identities::facade::CanonicalDigestId::new(
                        *self.program.state.support.initial_revision.as_bytes(),
                    ),
                ]
                || receipt.runtime_instance_id() != native.runtime_instance_id()
                || meaning.target().catalog() != self.contracts.catalog_digest()
                || meaning.target().schema().bytes() != receipt.schema_authority_digest()
            {
                return Err(QueryHomeTransitionPreparationDenial::Native(
                    RelationalHomeProgramContractDenial::TargetCatalogMismatch,
                ));
            }
            self.inventory
                .require_receipt(&receipt)
                .map_err(QueryHomeTransitionPreparationDenial::Compiler)?;
            self.program
                .bootstrap
                .graph
                .integration_handle()
                .source_owner_ref()
                .activate_home_transition_source(&receipt, &installation)
                .map_err(|cause| {
                    QueryHomeTransitionPreparationDenial::Compiler(author_source::denied(format!(
                        "successor Native companion attachment refused: {cause:?}"
                    )))
                })
        })();
        if let Err(cause) = checked {
            return Err(QueryHomeTransitionPromotionRefused {
                _target: self,
                _receipt: Box::new(receipt),
                _installation: installation,
                cause,
            });
        }
        self.program.state.transition_installation = Some(installation);
        let ownership = self
            .program
            .source_scope_ownership
            .take()
            .expect("a staged program retains its prepared ownership declarations");
        let publication = ownership.attach(ApplicationPublication::installed(&receipt));
        self.program
            .bootstrap
            .graph
            .attach_home_transition_publication(publication);
        self.program
            .bootstrap
            .attach_transition_native_receipt(receipt);
        Ok(PreparedExistingHomeSignalProgram {
            prepared: self.program,
        })
    }
}
