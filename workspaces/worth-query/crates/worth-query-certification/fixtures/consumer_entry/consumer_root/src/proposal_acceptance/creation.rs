//! Ordinary domain creation issues the model and its initial target occurrence.
use super::operation_authorization::ModelParticipant;
use super::schema::*;
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::{application_operation::*, application_schema::*, *};
use worth_query_host::facade::primary_graph::*;
mod authorization;
mod mutation_authorization;

pub struct CreationTargets {
    registry: WorthQueryInvariantMutationTarget<Schema, Registry>,
    principals: [WorthQueryInvariantMutationTarget<Schema, Principal>; 2],
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct CreateModel {
    pub name: String,
    pub key: u64,
    pub days: u64,
}
#[derive(Debug)]
pub struct Created;
#[derive(Debug)]
pub enum Denial {
    MissingRegistry,
}
worth_query_structured_value_binding!(pub InputBinding for CreateModel { identity:"proposal-application.create.input.v1" });
worth_query_structured_value_binding!(pub ResultBinding for Created { identity:"proposal-application.create.result.v1" });
worth_query_structured_value_binding!(pub DenialBinding for Denial { identity:"proposal-application.create.denial.v1" });
worth_query_operation!(pub Create for Schema, input InputBinding);

worth_query_operation_creates!(Create => [Model, Target]);
worth_query_operation_links!(Create => [ModelTarget, ModelParticipant]);
fn registry(_: &CreateModel) -> String {
    "models".to_owned()
}
worth_query_mutation_binding!(pub Binding for CreateModel, schema Schema,
    identity "proposal-application.create.binding.v1", input InputBinding, operation Create,
    result ResultBinding, idempotency u64, identity "proposal-application.create.key.v1",
    decision CreationTargets, denial DenialBinding,
    handler identity "proposal-application.create.handler.v1", program required,
    workflow_requirements ApplicationWorkflowExecutionRequirements::not_applicable(),
    outputs NoApplicationMutationOutputs,
    principal PrincipalBinding, mapping ExternalMapping, principal_entity Principal,
    principal_identity u64, identity_binding U64ApplicationValueBinding,
    scope RegistryName,
    field select_field::<_, _, _, String, _, _>(ProposalRecords, Registry, crate::proposal_acceptance::schema::storage_model::RegistryFacts, "RegistryName"), value registry,
);

pub struct Handler;
impl OperationHandler<Schema, Binding> for Handler {
    fn decide(
        &self,
        _: &CreateModel,
        reader: &mut DecisionReader<'_, '_, '_, Schema, Binding>,
    ) -> Result<CreationTargets, HandlerFailure<Denial>> {
        let observed = (|| -> Result<_, HandlerExecutionDenial> {
            let registry = reader.resolve_entity(
                select_field::<_, _, _, String, _, _>(
                    ProposalRecords,
                    Registry,
                    crate::proposal_acceptance::schema::storage_model::RegistryFacts,
                    "RegistryName",
                ),
                "models".to_owned(),
            )?;
            reader.field(
                &registry,
                select_field::<_, _, _, String, _, _>(
                    ProposalRecords,
                    Registry,
                    crate::proposal_acceptance::schema::storage_model::RegistryFacts,
                    "RegistryName",
                ),
            )?;
            let author = reader.resolve_entity(
                select_field::<_, _, _, u64, _, _>(
                    ProposalRecords,
                    Principal,
                    crate::proposal_acceptance::schema::storage_model::PrincipalFacts,
                    "PrincipalIdentity",
                ),
                1u64,
            )?;
            let reviewer = reader.resolve_entity(
                select_field::<_, _, _, u64, _, _>(
                    ProposalRecords,
                    Principal,
                    crate::proposal_acceptance::schema::storage_model::PrincipalFacts,
                    "PrincipalIdentity",
                ),
                2u64,
            )?;
            reader.field(
                &author,
                select_field::<_, _, _, u64, _, _>(
                    ProposalRecords,
                    Principal,
                    crate::proposal_acceptance::schema::storage_model::PrincipalFacts,
                    "PrincipalIdentity",
                ),
            )?;
            reader.field(
                &reviewer,
                select_field::<_, _, _, u64, _, _>(
                    ProposalRecords,
                    Principal,
                    crate::proposal_acceptance::schema::storage_model::PrincipalFacts,
                    "PrincipalIdentity",
                ),
            )?;
            Ok(CreationTargets {
                registry: reader.mutation_target(&registry)?,
                principals: [
                    reader.mutation_target(&author)?,
                    reader.mutation_target(&reviewer)?,
                ],
            })
        })();
        match observed {
            Ok(target) => Ok(target),
            Err(error) => Err(HandlerFailure::Execution(error)),
        }
    }
    fn build_candidate(
        &self,
        input: &CreateModel,
        decision: CreationTargets,
        writer: &mut CandidateWriter<'_, Schema, Binding>,
    ) -> Result<Created, HandlerFailure<Denial>> {
        let applied = (|| -> Result<(), HandlerExecutionDenial> {
            let registry = writer
                .projected_entity(&decision.registry)
                .map_err(HandlerExecutionDenial::new)?;
            let model = writer
                .create_entity_in_context(
                    &registry,
                    Model::reference(),
                    WorthQueryApplicationEntityKey::new(format!("model-{}", input.key))
                        .map_err(HandlerExecutionDenial::new)?,
                )
                .map_err(HandlerExecutionDenial::new)?;
            writer
                .initialize_field(
                    &model,
                    select_field::<_, _, _, String, _, _>(
                        ProposalRecords,
                        Model,
                        crate::proposal_acceptance::schema::storage_model::ModelFacts,
                        "ModelName",
                    ),
                    input.name.clone(),
                )
                .map_err(HandlerExecutionDenial::new)?;
            let target = writer
                .create_entity_in_context(
                    &registry,
                    Target::reference(),
                    WorthQueryApplicationEntityKey::new(format!("target-{}", input.key))
                        .map_err(HandlerExecutionDenial::new)?,
                )
                .map_err(HandlerExecutionDenial::new)?;
            writer
                .initialize_field(
                    &target,
                    select_field::<_, _, _, String, _, _>(
                        ProposalRecords,
                        Target,
                        crate::proposal_acceptance::schema::storage_model::TargetFacts,
                        "TargetName",
                    ),
                    "feature".to_owned(),
                )
                .map_err(HandlerExecutionDenial::new)?;
            writer
                .initialize_field(
                    &target,
                    select_field::<_, _, _, u64, _, _>(
                        ProposalRecords,
                        Target,
                        crate::proposal_acceptance::schema::storage_model::TargetFacts,
                        "Retention",
                    ),
                    input.days,
                )
                .map_err(HandlerExecutionDenial::new)?;
            writer
                .link(
                    ModelTarget::reference(),
                    format!("membership-{}", input.key),
                    &model,
                    &target,
                )
                .map_err(HandlerExecutionDenial::new)?;
            for (index, target) in decision.principals.iter().enumerate() {
                let participant = writer
                    .projected_entity(target)
                    .map_err(HandlerExecutionDenial::new)?;
                writer
                    .link(
                        ModelParticipant::reference(),
                        format!("model-{}-participant-{index}", input.key),
                        &model,
                        &participant,
                    )
                    .map_err(HandlerExecutionDenial::new)?;
            }
            authorization::issue(input, &registry, &model, &decision.principals, writer)?;
            mutation_authorization::issue(input, &registry, &model, &decision.principals, writer)
        })();
        match applied {
            Ok(()) => Ok(Created),
            Err(error) => Err(HandlerFailure::Execution(error)),
        }
    }
}

pub fn declare(
    schema: ApplicationSchemaDeclarationBuilder<Schema>,
) -> ApplicationSchemaDeclarationBuilder<Schema> {
    let op = Create::reference();
    mutation_authorization::declare(authorization::declare(
        schema
            .operation(op.definition().no_external_effect().no_aftermath().finish())
            .operation_projection_work_budget(op, 16)
            .operation_read_field(
                op,
                select_field::<_, _, _, String, _, _>(
                    ProposalRecords,
                    Registry,
                    crate::proposal_acceptance::schema::storage_model::RegistryFacts,
                    "RegistryName",
                ),
            )
            .operation_read_field(
                op,
                select_field::<_, _, _, u64, _, _>(
                    ProposalRecords,
                    Principal,
                    crate::proposal_acceptance::schema::storage_model::PrincipalFacts,
                    "PrincipalIdentity",
                ),
            )
            .operation_create(op, Model::reference())
            .operation_create(op, Target::reference())
            .operation_write(
                op,
                select_field::<_, _, _, String, _, _>(
                    ProposalRecords,
                    Model,
                    crate::proposal_acceptance::schema::storage_model::ModelFacts,
                    "ModelName",
                ),
            )
            .operation_write(
                op,
                select_field::<_, _, _, String, _, _>(
                    ProposalRecords,
                    Target,
                    crate::proposal_acceptance::schema::storage_model::TargetFacts,
                    "TargetName",
                ),
            )
            .operation_write(
                op,
                select_field::<_, _, _, u64, _, _>(
                    ProposalRecords,
                    Target,
                    crate::proposal_acceptance::schema::storage_model::TargetFacts,
                    "Retention",
                ),
            )
            .operation_link(op, ModelTarget::reference())
            .operation_link(op, ModelParticipant::reference())
            .application_mutation_binding::<Binding>(),
    ))
}
