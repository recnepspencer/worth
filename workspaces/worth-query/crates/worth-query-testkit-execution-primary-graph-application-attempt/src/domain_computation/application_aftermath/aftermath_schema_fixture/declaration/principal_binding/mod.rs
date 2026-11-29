//! Native principal fields retain their exact declared bindings.
use super::*;
use worth_query_declaration::facade::application_schema::fragment::select_field;
use worth_query_declaration::facade::application_schema::fragment::RecordSelection;
pub fn fixture_principal_binding() -> ApplicationPrincipalBindingRef<
    AftermathFixtureSchema,
    PrincipalBinding,
    FixtureEntity,
    FixtureEntity,
    u64,
    U64ApplicationValueBinding,
> {
    let identity = select_field::<_, _, _, <ExternalIdentityField as RecordSelection>::Value, _, _>(crate::domain_computation::application_aftermath::aftermath_schema_fixture::declaration::Fixture, crate::domain_computation::application_aftermath::aftermath_schema_fixture::declaration::FixtureEntity, crate::domain_computation::application_aftermath::aftermath_schema_fixture::declaration::IdentityAspect, "ExternalIdentityField");
    let status = select_field::<_, _, _, <MappingStatusField as RecordSelection>::Value, _, _>(crate::domain_computation::application_aftermath::aftermath_schema_fixture::declaration::Fixture, crate::domain_computation::application_aftermath::aftermath_schema_fixture::declaration::FixtureEntity, crate::domain_computation::application_aftermath::aftermath_schema_fixture::declaration::IdentityAspect, "MappingStatusField");
    let target = mapping_target();
    let principal_identity = select_field::<_, _, _, u64, _, _>(crate::domain_computation::application_aftermath::aftermath_schema_fixture::declaration::Fixture, crate::domain_computation::application_aftermath::aftermath_schema_fixture::declaration::FixtureEntity, crate::domain_computation::application_aftermath::aftermath_schema_fixture::declaration::IdentityAspect, "PrincipalIdentityField");
    ApplicationPrincipalBindingRef::from_requirements(
        "PrincipalBinding",
        ApplicationPrincipalBindingRequirements {
            mapping_identity: ApplicationPrincipalMappingIdentityRequirement::from_field(identity),
            mapping_status: ApplicationPrincipalMappingStatusRequirement::from_field(status),
            target: ApplicationPrincipalTargetRequirement::from_relation(target),
            principal_identity: ApplicationPrincipalIdentityRequirement::from_field(
                principal_identity,
            ),
        },
    )
}
