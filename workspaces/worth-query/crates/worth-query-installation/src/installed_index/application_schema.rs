mod binding;
pub(in crate::installed_index) mod denial_mapping;
mod validation;
pub use validation::WorthQueryCurrentRetainedMutationBinding;
pub use validation::{
    WorthQueryPrincipalBindingValidationAdmissionStop, WorthQueryValidatedPrincipalBinding,
};

use worth_query_declaration::facade::application_schema::{
    ApplicationSchema, ApplicationSchemaBindingIdentity,
};

use crate::application_schema::{
    WorthQueryInstalledApplicationSchemaDenial as Denial,
    WorthQueryInstalledApplicationSchemaDenialKind as DenialKind,
};

use super::WorthQueryInstalledPackageIndex;
use denial_mapping::map_index_denial_to_schema_denial;

impl WorthQueryInstalledPackageIndex {
    #[doc(hidden)]
    pub fn validate_bootstrap_target<Schema: ApplicationSchema>(
        &self,
        expected_binding: &ApplicationSchemaBindingIdentity,
        expected_index: &Self,
    ) -> Result<(), Denial> {
        let key = (Schema::OWNER.to_owned(), Schema::NAME.to_owned());
        let current = self
            .application_schemas
            .get(&key)
            .ok_or_else(|| Denial::new(DenialKind::SchemaNotInstalled, Schema::NAME))?;
        let authority = self
            .domain(Schema::OWNER)
            .map_err(map_index_denial_to_schema_denial)?;
        let binding = ApplicationSchemaBindingIdentity::from_installed_parts(
            authority.runtime_ordinal,
            authority.generation.ordinal(),
            *authority.package_identity().digest(),
            current.schema_identity(),
        );
        if &binding != expected_binding
            || (!std::ptr::eq(self, expected_index)
                && !expected_index
                    .application_schemas
                    .get(&key)
                    .is_some_and(|expected| expected.declaration() == current.declaration()))
        {
            return Err(Denial::new(DenialKind::SchemaMeaningChanged, Schema::NAME));
        }
        Ok(())
    }
}
