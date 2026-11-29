//! Conventional edit access follows the fixture's seeded grantor edge.
use super::*;

struct EditLiveBoard;
struct LiveBoardEditorPolicy;
impl OperationRequiresAbility<MutateLiveBoardOp> for EditLiveBoard {}

pub(super) fn register(
    builder: ApplicationSchemaDeclarationBuilder<Schema>,
) -> ApplicationSchemaDeclarationBuilder<Schema> {
    let principal: ApplicationEntityRef<Schema, Principal> = Principal::reference();
    let editor = ApplicationAuthorizationPathBuilder::from_principal(principal)
        .forward(GrantGrantor::reference())
        .forward(GrantResource::reference())
        .allow(Project::reference());
    let ability = ApplicationAbilityRef::<_, EditLiveBoard, Project>::from_schema_identifiers(
        "EditLiveBoard",
        "Project",
    );
    let policy = ApplicationPolicyRef::<_, LiveBoardEditorPolicy>::from_schema_identifier(
        "LiveBoardEditorPolicy",
    );
    builder
        .ability(ability)
        .policy(policy)
        .ability_policy(ability, policy, [editor])
        .operation_requires_ability(MutateLiveBoardOp::reference(), ability)
}
