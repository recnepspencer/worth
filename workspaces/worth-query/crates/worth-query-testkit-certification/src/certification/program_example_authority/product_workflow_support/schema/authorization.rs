//! The temporal example authorizes its seeded editor and each mapping's own principal.
use super::*;

struct EditTemporalIntent;
struct EditTemporalIntentPolicy;
struct ManageTemporalMapping;
struct ManageTemporalMappingPolicy;

impl OperationRequiresAbility<AmendTemporal> for EditTemporalIntent {}
impl OperationRequiresAbility<ExecuteTemporal> for EditTemporalIntent {}
impl OperationRequiresAbility<RevokeTemporalPrincipal> for ManageTemporalMapping {}

pub(super) fn declare(
    schema: ApplicationSchemaDeclarationBuilder<TemporalHostSchema>,
) -> ApplicationSchemaDeclarationBuilder<TemporalHostSchema> {
    let edit =
        ApplicationAbilityRef::<_, EditTemporalIntent, TemporalIntent>::from_schema_identifiers(
            "EditTemporalIntent",
            "TemporalIntent",
        );
    let edit_policy = ApplicationPolicyRef::<_, EditTemporalIntentPolicy>::from_schema_identifier(
        "EditTemporalIntentPolicy",
    );
    let editor = ApplicationAuthorizationPathBuilder::from_principal(Principal::reference())
        .reverse(TemporalIntentEditor::reference())
        .allow(TemporalIntent::reference());
    let manage =
        ApplicationAbilityRef::<_, ManageTemporalMapping, ExternalMapping>::from_schema_identifiers(
            "ManageTemporalMapping",
            "ExternalMapping",
        );
    let manage_policy =
        ApplicationPolicyRef::<_, ManageTemporalMappingPolicy>::from_schema_identifier(
            "ManageTemporalMappingPolicy",
        );
    let self_mapping = ApplicationAuthorizationPathBuilder::from_principal(Principal::reference())
        .reverse(MappingTarget::reference())
        .allow(ExternalMapping::reference());
    schema
        .policy(edit_policy)
        .ability(edit)
        .ability_policy(edit, edit_policy, [editor])
        .operation_requires_ability(AmendTemporal::reference(), edit)
        .operation_requires_ability(ExecuteTemporal::reference(), edit)
        .policy(manage_policy)
        .ability(manage)
        .ability_policy(manage, manage_policy, [self_mapping])
        .operation_requires_ability(RevokeTemporalPrincipal::reference(), manage)
}
