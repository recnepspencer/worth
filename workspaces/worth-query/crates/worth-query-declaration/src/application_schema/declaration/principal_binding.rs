//! Install the schema's principal identity and its declared field contracts.
use super::super::ApplicationPrincipalBindingRef;
use super::{ApplicationSchemaDeclarationBuilder, ApplicationSchemaMember};

impl<Schema> ApplicationSchemaDeclarationBuilder<Schema> {
    pub fn principal_binding<
        Binding,
        Mapping,
        Principal,
        PrincipalIdentity,
        PrincipalIdentityBinding,
    >(
        mut self,
        binding: ApplicationPrincipalBindingRef<
            Schema,
            Binding,
            Mapping,
            Principal,
            PrincipalIdentity,
            PrincipalIdentityBinding,
        >,
    ) -> Self {
        self.principal_fields.expect(
            binding.name(),
            [
                &binding.mapping_field_bindings()[0],
                &binding.mapping_field_bindings()[1],
                binding.principal_identity_binding_recipe(),
            ],
            binding.global_source().is_some(),
        );
        if binding.global_source().is_none() {
            for field in binding.mapping_field_bindings() {
                self.member_provenance.fragments.expect_field(field.clone());
            }
        }
        self.member_provenance
            .fragments
            .expect_field(binding.principal_identity_binding_recipe().clone());
        self.members
            .push(ApplicationSchemaMember::PrincipalBinding {
                binding: binding.name().to_string(),
                global_source: binding.global_source().map(str::to_owned),
                mapping_entity: binding.mapping_entity().to_string(),
                identity_aspect: binding.identity_aspect().to_string(),
                identity_field: binding.identity_field().to_string(),
                status_aspect: binding.status_aspect().to_string(),
                status_field: binding.status_field().to_string(),
                target_relation: binding.target_relation().to_string(),
                principal_entity: binding.principal_entity().to_string(),
                principal_identity_aspect: binding.principal_identity_aspect().to_string(),
                principal_identity_field: binding.principal_identity_field().to_string(),
                principal_identity_scalar_family: binding.principal_identity_scalar_family(),
                principal_identity_value_type: binding.principal_identity_value_type().to_string(),
            });
        self
    }
}
