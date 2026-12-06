use super::schema::*;
use serde::{Deserialize, Serialize};
use worth_query_decl::facade::{application_schema::*, WorthQueryAction};
use worth_query_host::facade::primary_graph::*;

pub type Target<Entity> = WorthQueryInvariantMutationTarget<Schema, Entity>;
pub type Failure = HandlerFailure<WorthQueryOperationBodyDenial>;

pub fn execution(cause: impl std::error::Error + Send + Sync + 'static) -> Failure {
    HandlerFailure::Execution(HandlerExecutionDenial::new(cause))
}

#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(schema = Schema, context = Context, namespace = HISTORY, member, program, principal_only,
    input = SetInputValue, operation = SetInputOp, binding = SetInputBinding, delivery = InputSet,
    result = UnitApplicationValueBinding, decision = Target<Input>,
    access(
        read_entities: [Input];
        read_fields: [InputRow::COL.id, InputRow::COL.value];
        writes: [InputRow::COL.value];
    )
)]
pub struct SetInput {
    #[worth_query(scope = InputRow::COL.id)]
    pub id: u64,
    pub value: u64,
}

pub struct SetInputHandler;
impl OperationHandler<Schema, SetInputBinding> for SetInputHandler {
    fn decide(
        &self,
        input: &SetInput,
        reader: &mut DecisionReader<'_, '_, '_, Schema, SetInputBinding>,
    ) -> Result<Target<Input>, Failure> {
        let target = reader
            .resolve_entity(InputRow::COL.id, input.id)
            .map_err(execution)?;
        reader
            .field(&target, InputRow::COL.value)
            .map_err(execution)?;
        reader.mutation_target(&target).map_err(execution)
    }

    fn build_candidate(
        &self,
        input: &SetInput,
        target: Target<Input>,
        writer: &mut CandidateWriter<'_, Schema, SetInputBinding>,
    ) -> Result<(), Failure> {
        let target = writer.projected_entity(&target).map_err(execution)?;
        writer
            .write_field(&target, InputRow::COL.value, input.value)
            .map_err(execution)
    }
}
