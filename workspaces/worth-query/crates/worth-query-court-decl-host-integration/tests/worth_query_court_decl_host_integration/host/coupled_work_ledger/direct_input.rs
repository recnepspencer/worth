//! A keyed mutation with no required producer, for the single-action Session path.
use super::schema::*;
use serde::{Deserialize, Serialize};
use worth_query_decl::facade::{application_schema::*, WorthQueryAction};
use worth_query_host::facade::primary_graph::*;

#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(schema = Schema, context = Context, namespace = LEDGER, member, program, principal_only,
    input = DirectInputValue, operation = DirectInputOp, binding = DirectInputBinding, delivery = InputChanged,
    result = UnitApplicationValueBinding, decision = WorthQueryInvariantMutationTarget<Schema, Input>,
    access(
        read_entities: [Input];
        read_fields: [InputRow::COL.id, InputRow::COL.value];
        writes: [InputRow::COL.value];
    )
)]
pub struct DirectInput {
    #[worth_query(scope = InputRow::COL.id)]
    pub input: u64,
    pub value: u64,
}

type Target = WorthQueryInvariantMutationTarget<Schema, Input>;
type Failure = HandlerFailure<WorthQueryOperationBodyDenial>;

fn execution(cause: impl std::error::Error + Send + Sync + 'static) -> Failure {
    HandlerFailure::Execution(HandlerExecutionDenial::new(cause))
}

pub struct DirectInputHandler;
impl OperationHandler<Schema, DirectInputBinding> for DirectInputHandler {
    fn decide(
        &self,
        intent: &DirectInput,
        reader: &mut DecisionReader<'_, '_, '_, Schema, DirectInputBinding>,
    ) -> Result<Target, Failure> {
        let input = reader
            .resolve_entity(InputRow::COL.id, intent.input)
            .map_err(execution)?;
        reader
            .field(&input, InputRow::COL.value)
            .map_err(execution)?;
        reader.mutation_target(&input).map_err(execution)
    }

    fn build_candidate(
        &self,
        intent: &DirectInput,
        target: Target,
        writer: &mut CandidateWriter<'_, Schema, DirectInputBinding>,
    ) -> Result<(), Failure> {
        let input = writer.projected_entity(&target).map_err(execution)?;
        writer
            .write_field(&input, InputRow::COL.value, intent.value)
            .map_err(execution)
    }
}
