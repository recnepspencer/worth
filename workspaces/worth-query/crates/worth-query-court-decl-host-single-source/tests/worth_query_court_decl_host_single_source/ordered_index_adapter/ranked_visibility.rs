//! Grant and revoke row membership without changing the authoritative document.
use super::authorization::{workspace_editor_ability, EditWorkspace};
use super::queries::{BodyResultBinding, DaymarkContext};
use super::schema::*;
use worth_foundational::facade::WorthValue;
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::{
    application_operation::*, application_schema::*, worth_query_mutation_binding,
    worth_query_operation, worth_query_structured_value_binding,
};
use worth_query_host::facade::primary_graph::*;

#[derive(Clone, Debug, WorthValue)]
pub struct SetTaskVisibility {
    pub workspace: String,
    pub key: u64,
    pub disclosed: bool,
}

worth_query_structured_value_binding!(pub VisibilityInput for SetTaskVisibility {
    identity: "ordered-index-adapter.visibility-input.v1",
    capture_input: true
});
worth_query_operation!(pub SetTaskVisibilityOp for DaymarkSchema, input VisibilityInput;
    access {
        read_entities: [Workspace, TaskItem];
        read_fields: [
            select_field::<_, _, _, String, _, _>(Daymark, Workspace, WorkspaceFacts, "WorkspaceKey"),
            select_field::<_, _, _, u64, _, _>(Daymark, TaskItem, TaskFacts, "TaskKey")
        ];
        read_relations: [ContainsTask];
        links: [ContainsTask];
        unlinks: [ContainsTask];
    }
);

impl OperationRequiresAbility<SetTaskVisibilityOp> for EditWorkspace {}

fn workspace(input: &SetTaskVisibility) -> String {
    input.workspace.clone()
}

pub struct VisibilityDecision {
    workspace: WorthQueryInvariantMutationTarget<DaymarkSchema, Workspace>,
    task: WorthQueryInvariantMutationTarget<DaymarkSchema, TaskItem>,
}

worth_query_mutation_binding!(pub VisibilityBinding for SetTaskVisibility, schema DaymarkSchema, context DaymarkContext,
    identity "ordered-index-adapter.visibility-binding.v1", input VisibilityInput,
    operation SetTaskVisibilityOp, result BodyResultBinding,
    decision VisibilityDecision,
    handler identity "ordered-index-adapter.visibility-handler.v1", program required,
    outputs NoApplicationMutationOutputs,
    scope WorkspaceKeyField, field select_field::<_, _, _, String, _, _>(Daymark, Workspace, WorkspaceFacts, "WorkspaceKey"), value workspace,
);

pub(super) fn register(
    schema: ApplicationSchemaDeclarationBuilder<DaymarkSchema>,
) -> ApplicationSchemaDeclarationBuilder<DaymarkSchema> {
    schema
        .declared_operation::<SetTaskVisibilityOp>(
            SetTaskVisibilityOp::reference()
                .definition()
                .no_external_effect()
                .no_aftermath()
                .finish(),
        )
        .application_mutation_binding::<VisibilityBinding>()
        .operation_requires_ability(SetTaskVisibilityOp::reference(), workspace_editor_ability())
}

pub(super) struct VisibilityHandler;

impl OperationHandler<DaymarkSchema, VisibilityBinding> for VisibilityHandler {
    fn declared_durable_capabilities() -> Option<&'static [WorthQueryOperationDurableCapability]> {
        Some(&[])
    }

    fn decide(
        &self,
        input: &SetTaskVisibility,
        reader: &mut DecisionReader<'_, '_, '_, DaymarkSchema, VisibilityBinding>,
    ) -> Result<VisibilityDecision, HandlerFailure<WorthQueryOperationBodyDenial>> {
        let result = (|| {
            let workspace = reader.resolve_entity(
                select_field::<_, _, _, String, _, _>(
                    Daymark,
                    Workspace,
                    WorkspaceFacts,
                    "WorkspaceKey",
                ),
                input.workspace.clone(),
            )?;
            let task = reader.resolve_entity(
                select_field::<_, _, _, u64, _, _>(Daymark, TaskItem, TaskFacts, "TaskKey"),
                input.key,
            )?;
            reader.entity(&workspace, Workspace::reference())?;
            reader.entity(&task, TaskItem::reference())?;
            reader
                .relations_from(ContainsTask::reference(), &workspace)
                .map_err(HandlerExecutionDenial::new)?;
            Ok(VisibilityDecision {
                workspace: reader.mutation_target(&workspace)?,
                task: reader.mutation_target(&task)?,
            })
        })();
        result.map_err(HandlerFailure::Execution)
    }

    fn build_candidate(
        &self,
        input: &SetTaskVisibility,
        decision: VisibilityDecision,
        writer: &mut CandidateWriter<'_, DaymarkSchema, VisibilityBinding>,
    ) -> Result<(), HandlerFailure<WorthQueryOperationBodyDenial>> {
        let result = (|| {
            let workspace = writer.projected_entity(&decision.workspace)?;
            let task = writer.projected_entity(&decision.task)?;
            if input.disclosed {
                writer.link(
                    ContainsTask::reference(),
                    format!("contains-{}", input.key),
                    &workspace,
                    &task,
                )
            } else {
                writer.unlink(ContainsTask::reference(), &workspace, &task)
            }
        })();
        result.map_err(|cause| HandlerFailure::Execution(HandlerExecutionDenial::new(cause)))
    }
}
