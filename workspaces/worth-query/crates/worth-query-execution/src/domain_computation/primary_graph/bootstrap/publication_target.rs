use super::{
    primary_graph_denial, ApplicationSchema, WorthQueryExecutionInstallationAuthority,
    WorthQueryExecutionRuntime, WorthQueryPrimaryGraphBootstrap,
    WorthQueryPrimaryGraphInstallationDenial, WorthQueryPrimaryGraphInstallationDenialKind,
};
use worth_query_execution_lineage::facade::ports::PrimaryGraphInternalPort as _;
use worth_query_execution_query::facade::ports::QueryExecutionRuntimeInternalPort as _;

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphBootstrap<Schema> {
    pub(super) fn validate_publication_target(
        &self,
        runtime: &WorthQueryExecutionRuntime,
        authority: &WorthQueryExecutionInstallationAuthority,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
        if self.runtime_authority != runtime.authority_identity() || !authority.belongs_to(runtime)
        {
            return Err(primary_graph_denial(
                WorthQueryPrimaryGraphInstallationDenialKind::ForeignRuntime,
                "primary graph bootstrap belongs to another execution runtime",
            ));
        }
        if runtime.primary_graph().is_some() {
            return Err(primary_graph_denial(
                WorthQueryPrimaryGraphInstallationDenialKind::AlreadyInstalled,
                "execution runtime already owns a primary graph",
            ));
        }
        if !self.native_installation_receipt().is_some_and(|receipt| {
            receipt.runtime_instance_id() == self.graph.relational_runtime_instance_id()
                && receipt.custom_invariant_generation() == 1
                && receipt.custom_invariant_inventory_digest()
                    == &self.expected_invariant_inventory_digest
        }) {
            return Err(primary_graph_denial(
                WorthQueryPrimaryGraphInstallationDenialKind::InvariantInstallationReceiptMismatch,
                "initial invariant installation receipt no longer matches the primary graph",
            ));
        }
        if self.owner_declared_schema {
            return runtime
                .installed_packages()
                .validate_bootstrap_target::<Schema>(
                    self.graph.binding_identity(),
                    &self.installed_packages,
                )
                .map_err(|denial| {
                    primary_graph_denial(
                        WorthQueryPrimaryGraphInstallationDenialKind::StaleInstalledSchema,
                        denial.subject(),
                    )
                });
        }
        // Builder-authored schemas still need the schema owner's declaration
        // checked against the installed index before publication.
        let declaration = Schema::declaration().map_err(|denial| {
            primary_graph_denial(
                WorthQueryPrimaryGraphInstallationDenialKind::StaleInstalledSchema,
                format!("{denial:?}"),
            )
        })?;
        let current = runtime
            .installed_packages()
            .bind_application_schema(declaration)
            .map_err(|denial| {
                primary_graph_denial(
                    WorthQueryPrimaryGraphInstallationDenialKind::StaleInstalledSchema,
                    denial.subject(),
                )
            })?;
        if current.binding_identity() != *self.graph.binding_identity() {
            return Err(primary_graph_denial(
                WorthQueryPrimaryGraphInstallationDenialKind::StaleInstalledSchema,
                "installed schema generation changed after bootstrap preparation",
            ));
        }
        Ok(())
    }
}

impl<S: worth_query_installation::facade::ApplicationSchema>
    super::WorthQueryPrimaryGraphBootstrap<S>
{
    pub(in crate::domain_computation::primary_graph) fn native_installation_receipt(
        &self,
    ) -> Option<&worth_relational::facade::runtime::RelationalInitialSchemaInstallationReceipt>
    {
        self.invariant_installation_receipt.as_ref()
    }

    pub(in crate::domain_computation::primary_graph) fn attach_transition_native_receipt(
        &mut self,
        receipt: worth_relational::facade::runtime::RelationalInitialSchemaInstallationReceipt,
    ) {
        assert!(self.invariant_installation_receipt.is_none());
        self.invariant_installation_receipt = Some(receipt);
    }
}
