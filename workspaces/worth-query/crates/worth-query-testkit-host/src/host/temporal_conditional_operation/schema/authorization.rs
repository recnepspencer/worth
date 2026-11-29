//! Authorizes temporal operations against fixture-owned intents and principal mappings.
use super::*;

pub struct TemporalOperationAuthorization;
struct EditTemporalIntent;
struct ManageTemporalMapping;
struct TemporalOperationPolicy;

impl OperationRequiresAbility<ExecuteTemporal> for EditTemporalIntent {}
impl OperationRequiresAbility<AmendTemporal> for EditTemporalIntent {}
impl OperationRequiresAbility<AmendTemporalAndPublishDefinition> for EditTemporalIntent {}
impl OperationRequiresAbility<RevokeTemporalPrincipal> for ManageTemporalMapping {}

impl Registration<TemporalHostSchema> for TemporalOperationAuthorization {
    fn register(
        builder: ApplicationSchemaDeclarationBuilder<TemporalHostSchema>,
    ) -> Result<
        ApplicationSchemaDeclarationBuilder<TemporalHostSchema>,
        ApplicationSchemaDeclarationDenial,
    > {
        let policy = ApplicationPolicyRef::<_, TemporalOperationPolicy>::from_schema_identifier(
            "TemporalOperationPolicy",
        );
        let edit =
            ApplicationAbilityRef::<_, EditTemporalIntent, TemporalIntent>::from_schema_identifiers(
                "EditTemporalIntent",
                "TemporalIntent",
            );
        let editor = ApplicationAuthorizationPathBuilder::from_principal(Principal::reference())
            .reverse(TemporalIntentEditor::reference())
            .allow(TemporalIntent::reference());
        let manage =
            ApplicationAbilityRef::<_, ManageTemporalMapping, ExternalMapping>::from_schema_identifiers(
                "ManageTemporalMapping",
                "ExternalMapping",
            );
        let self_mapping =
            ApplicationAuthorizationPathBuilder::from_principal(Principal::reference())
                .reverse(MappingTarget::reference())
                .allow(ExternalMapping::reference());

        Ok(builder
            .policy(policy)
            .ability(edit)
            .ability_policy(edit, policy, [editor])
            .operation_requires_ability(ExecuteTemporal::reference(), edit)
            .operation_requires_ability(AmendTemporal::reference(), edit)
            .operation_requires_ability(AmendTemporalAndPublishDefinition::reference(), edit)
            .ability(manage)
            .ability_policy(manage, policy, [self_mapping])
            .operation_requires_ability(RevokeTemporalPrincipal::reference(), manage))
    }
}
