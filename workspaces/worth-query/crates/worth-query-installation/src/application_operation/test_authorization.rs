//! Unrelated operation tests install a real ability over the authentication model.
use crate::application_principal_binding_tests::{
    Bindings, ExternalIdentityField, ExternalMapping, MappingStatusField, MappingTarget, Principal,
    PrincipalIdentityField,
};
use worth_query_declaration::facade::application_schema::{fragment as records, *};

struct FixtureAbility;
struct FixturePolicy;
impl<Operation> OperationRequiresAbility<Operation> for FixtureAbility {}

pub(crate) struct FixtureAuthority;
impl records::Fragment for FixtureAuthority {
    const NAME: &'static str = "FixtureAuthority";
    type Bindings = Bindings;
    type Members = (ExternalMapping, Principal);
}

pub(crate) fn self_scoped_ability<Schema, Operation, Input>(
    builder: ApplicationSchemaDeclarationBuilder<Schema>,
    operation: ApplicationOperationRef<Schema, Operation, Input>,
) -> ApplicationSchemaDeclarationBuilder<Schema> {
    let scope: ApplicationEntityRef<Schema, Principal> = records::entity(FixtureAuthority, Principal);
    let ability =
        ApplicationAbilityRef::<Schema, FixtureAbility, Principal>::from_schema_identifiers(
            "FixtureSelfAccess",
            scope.name(),
        );
    let policy =
        ApplicationPolicyRef::<Schema, FixturePolicy>::from_schema_identifier("FixtureSelfPolicy");
    let path = ApplicationAuthorizationPathBuilder::from_principal(scope).allow(scope);
    let principal =
        ApplicationPrincipalBindingRef::<Schema, FixtureAuthority, _, _, _, _>::from_requirements(
            "FixturePrincipalBinding",
            ApplicationPrincipalBindingRequirements {
                mapping_identity: ApplicationPrincipalMappingIdentityRequirement::from_field(
                    ExternalIdentityField::at("ExternalIdentityField"),
                ),
                mapping_status: ApplicationPrincipalMappingStatusRequirement::from_field(
                    MappingStatusField::at("MappingStatusField"),
                ),
                target: ApplicationPrincipalTargetRequirement::from_relation(records::relation(
                    FixtureAuthority,
                    ExternalMapping,
                    MappingTarget,
                )),
                principal_identity: ApplicationPrincipalIdentityRequirement::from_field(
                    PrincipalIdentityField::at("PrincipalIdentityField"),
                ),
            },
        );
    builder
        .principal_binding(principal)
        .policy(policy)
        .ability(ability)
        .ability_policy(ability, policy, [path])
        .operation_requires_ability(operation, ability)
}
