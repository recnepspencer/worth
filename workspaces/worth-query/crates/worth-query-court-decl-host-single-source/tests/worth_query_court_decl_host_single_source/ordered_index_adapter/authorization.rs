//! Mutations are authorized by the seeded editor edge and workspace membership.
use super::*;
use worth_query_decl::facade::application_schema::fragment::{entity, relation, Relation};

pub struct WorkspaceEditor;

impl Relation for WorkspaceEditor {
    const NAME: &'static str = "WorkspaceEditor";
    type To = Workspace;
}

impl WorkspaceEditor {
    pub fn reference() -> ApplicationRelationRef<DaymarkSchema, Self, Principal, Workspace> {
        relation(Daymark, Principal, Self)
    }
}

pub struct EditWorkspace;
impl OperationRequiresAbility<CreateTaskOp> for EditWorkspace {}
impl OperationRequiresAbility<DeleteTaskOp> for EditWorkspace {}

pub(super) fn workspace_editor_ability(
) -> ApplicationAbilityRef<DaymarkSchema, EditWorkspace, Workspace> {
    ApplicationAbilityRef::from_schema_identifiers("EditFixtureWorkspace", "Workspace")
}

pub struct EditTask;
impl OperationRequiresAbility<RenameTaskOp> for EditTask {}
impl OperationRequiresAbility<RescheduleTaskOp> for EditTask {}

pub struct EditorAuthorization;

impl Registration<DaymarkSchema> for EditorAuthorization {
    fn register(
        schema: ApplicationSchemaDeclarationBuilder<DaymarkSchema>,
    ) -> Result<
        ApplicationSchemaDeclarationBuilder<DaymarkSchema>,
        ApplicationSchemaDeclarationDenial,
    > {
        let workspace = workspace_editor_ability();
        let task =
            ApplicationAbilityRef::<DaymarkSchema, EditTask, TaskItem>::from_schema_identifiers(
                "EditFixtureTask",
                "TaskItem",
            );
        let policy = ApplicationPolicyRef::<DaymarkSchema, Self>::from_schema_identifier(
            "FixtureWorkspaceEditorPolicy",
        );
        let editor_path = || {
            ApplicationAuthorizationPathBuilder::from_principal(entity(Daymark, Principal))
                .forward(WorkspaceEditor::reference())
        };
        Ok(schema
            .policy(policy)
            .ability(workspace)
            .ability(task)
            .ability_policy(
                workspace,
                policy,
                [editor_path().allow(Workspace::reference())],
            )
            .ability_policy(
                task,
                policy,
                [editor_path()
                    .forward(ContainsTask::reference())
                    .allow(TaskItem::reference())],
            )
            .operation_requires_ability(CreateTaskOp::reference(), workspace)
            .operation_requires_ability(DeleteTaskOp::reference(), workspace)
            .operation_requires_ability(RenameTaskOp::reference(), task)
            .operation_requires_ability(RescheduleTaskOp::reference(), task))
    }
}
