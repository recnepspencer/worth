//! The court's mutation bindings require the selected principal's editor edge.
use super::*;
use crate::related_absence::{
    indexed_edge::source::ObserveStrengthOp,
    mutations::{MutateBoardOp, ObserveReadyOp},
};

pub struct BoardEditor;

impl Relation for BoardEditor {
    const NAME: &'static str = "BoardEditor";
    type To = Project;
}

impl BoardEditor {
    pub fn reference() -> ApplicationRelationRef<Schema, Self, Principal, Project> {
        relation(Board, Principal, Self)
    }
}

pub struct EditorAuthorization;
impl OperationRequiresAbility<MutateBoardOp> for EditorAuthorization {}
impl OperationRequiresAbility<ObserveReadyOp> for EditorAuthorization {}
impl OperationRequiresAbility<ObserveStrengthOp> for EditorAuthorization {}

impl Registration<Schema> for EditorAuthorization {
    fn register(
        builder: ApplicationSchemaDeclarationBuilder<Schema>,
    ) -> Result<ApplicationSchemaDeclarationBuilder<Schema>, ApplicationSchemaDeclarationDenial> {
        let ability = ApplicationAbilityRef::<Schema, Self, Project>::from_schema_identifiers(
            "EditFixtureBoard", "Project",
        );
        let policy = ApplicationPolicyRef::<Schema, Self>::from_schema_identifier(
            "FixtureBoardEditorPolicy",
        );
        let principal: ApplicationEntityRef<Schema, Principal> = entity(Board, Principal);
        let path = ApplicationAuthorizationPathBuilder::from_principal(principal)
            .forward(BoardEditor::reference())
            .allow(Project::reference());
        Ok(builder
            .policy(policy)
            .ability(ability)
            .ability_policy(ability, policy, [path])
            .operation_requires_ability(MutateBoardOp::reference(), ability)
            .operation_requires_ability(ObserveReadyOp::reference(), ability)
            .operation_requires_ability(ObserveStrengthOp::reference(), ability))
    }
}
