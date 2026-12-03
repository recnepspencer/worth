use super::{ApplicationSchema, WorthQueryInstalledApplicationSchema};
use crate::application_operation::binding::{
    compile_application_mutation_catalog, WorthQueryInstalledApplicationMutationCatalog,
};
use crate::application_query::binding::{
    compile_application_query_catalog, WorthQueryInstalledApplicationQueryCatalog,
};
use crate::application_resource::WorthQueryInstalledApplicationResourceCatalog;
use crate::application_schema::{
    compilation::CompiledApplicationSchema,
    invariant::WorthQueryInstalledApplicationInvariantCatalog, ApplicationSchemaCompilationDenial,
};

impl<Schema: ApplicationSchema> WorthQueryInstalledApplicationSchema<Schema> {
    #[doc(hidden)]
    pub const fn is_owner_declared(&self) -> bool {
        self.owner_declared
    }

    pub(crate) fn portable_operation_contract(
        &self,
        operation: &str,
        input_type: &str,
    ) -> Option<&crate::package::WorthQueryPortableApplicationOperationContractRecord> {
        // The admitted spine is sorted by (schema, operation, input type).
        let records = &self.portable_operation_contracts;
        records
            .binary_search_by(|record| {
                (record.operation(), record.input_type().as_str()).cmp(&(operation, input_type))
            })
            .ok()
            .map(|index| &records[index])
    }

    pub(crate) fn from_compilation(
        compiled: CompiledApplicationSchema<Schema>,
        owner_declared: bool,
    ) -> Result<Self, ApplicationSchemaCompilationDenial> {
        let invariant_catalog =
            WorthQueryInstalledApplicationInvariantCatalog::compile(&compiled.schema);
        let mut installed = Self {
            identity_budget: compiled.identity_budget,
            operation_catalog: compiled.operation_catalog,
            installed_operations: Default::default(),
            mutation_bindings: Default::default(),
            query_bindings: Default::default(),
            adapter_identities: Default::default(),
            package_authority: compiled.package_authority,
            schema_name: compiled.schema_name,
            schema_identity: compiled.schema_identity,
            schema: compiled.schema,
            owner_declared,
            member_provenance: compiled.member_provenance,
            capability_registry: compiled.capability_registry,
            authorization_policy_registry: compiled.authorization_policy_registry,
            value_binding_catalog: compiled.value_binding_catalog,
            name_scheme_catalog: compiled.name_scheme_catalog,
            native_contract_catalog: compiled.native_contract_catalog,
            portable_native_contracts: compiled.portable_native_contracts,
            portable_operation_contracts: compiled.portable_operation_contracts,
            installation_canonical_work: compiled.installation_canonical_work,
            query_catalog: WorthQueryInstalledApplicationQueryCatalog::default(),
            mutation_catalog: WorthQueryInstalledApplicationMutationCatalog::default(),
            resource_catalog: WorthQueryInstalledApplicationResourceCatalog::default(),
            invariant_catalog,
            _schema: compiled.marker,
        };
        let members = if installed.member_provenance.query_bindings().is_empty()
            && installed.member_provenance.mutation_bindings().is_empty()
        {
            super::InstalledBindingMembers::default()
        } else {
            super::InstalledBindingMembers::new(installed.schema.members())
        };
        installed.query_catalog = compile_application_query_catalog(&installed, &members)
            .map_err(ApplicationSchemaCompilationDenial::Query)?;
        installed.mutation_catalog = compile_application_mutation_catalog(&installed, &members)
            .map_err(ApplicationSchemaCompilationDenial::Operation)?;
        installed.resource_catalog =
            WorthQueryInstalledApplicationResourceCatalog::compile(&installed)
                .map_err(ApplicationSchemaCompilationDenial::Resource)?;
        Ok(installed)
    }
}
