use super::schema::*;
use serde::{Deserialize, Serialize};
use worth_query_decl::facade::{
    application_operation::*, application_program::WorthQueryApplicationOutputDemand,
    application_schema::*, WorthQueryAction, WorthQueryProducer,
};
use worth_query_host::facade::{application_contribution::*, primary_graph::*};

type Failure = HandlerFailure<WorthQueryOperationBodyDenial>;
type Target<E> = WorthQueryInvariantMutationTarget<Schema, E>;

fn execution(cause: impl std::error::Error + Send + Sync + 'static) -> Failure {
    HandlerFailure::Execution(HandlerExecutionDenial::new(cause))
}

#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(schema = Schema, context = Context, namespace = LEDGER, member, program, principal_only,
    input = SetInputValue, operation = SetInputOp, binding = SetInputBinding, delivery = InputSet,
    result = UnitApplicationValueBinding, decision = Option<Target<Input>>,
    access(
        read_entities: [Input];
        read_fields: [InputRow::COL.id, InputRow::COL.value];
        writes: [InputRow::COL.value];
    )
)]
pub struct SetInput {
    #[worth_query(scope = InputRow::COL.id)]
    pub input: u64,
    pub value: Option<u64>,
    pub owner: u64,
}

pub struct SetInputHandler;
impl OperationHandler<Schema, SetInputBinding> for SetInputHandler {
    fn decide(
        &self,
        intent: &SetInput,
        reader: &mut DecisionReader<'_, '_, '_, Schema, SetInputBinding>,
    ) -> Result<Option<Target<Input>>, Failure> {
        if intent.value.is_none() {
            return Ok(None);
        }
        let input = reader
            .resolve_entity(InputRow::COL.id, intent.input)
            .map_err(execution)?;
        reader
            .field(&input, InputRow::COL.value)
            .map_err(execution)?;
        Ok(Some(reader.mutation_target(&input).map_err(execution)?))
    }

    fn build_candidate(
        &self,
        intent: &SetInput,
        target: Option<Target<Input>>,
        writer: &mut CandidateWriter<'_, Schema, SetInputBinding>,
    ) -> Result<(), Failure> {
        if let (Some(target), Some(value)) = (target, intent.value) {
            let input = writer.projected_entity(&target).map_err(execution)?;
            writer
                .write_field(&input, InputRow::COL.value, value)
                .map_err(execution)?;
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(schema = Schema, context = Context, namespace = LEDGER, member, principal_only,
    input = RefreshValue, operation = RefreshOp, binding = RefreshBinding,
    result = UnitApplicationValueBinding, decision = Target<Owner>,
    outputs = RefreshOutputs, require_from_query = ReadOwnerQuery,
    access(
        read_entities: [Owner];
        read_fields: [OwnerRow::COL.id, OutputRow::COL.value];
        writes: [OutputRow::COL.value];
    )
)]
pub struct Refresh {
    #[worth_query(scope = OwnerRow::COL.id)]
    pub owner: u64,
    pub value: u64,
}

pub struct RefreshOutputs;
pub struct PreservedOwner;
impl WorthQueryApplicationOutputRole for PreservedOwner {
    type Schema = Schema;
    type Contract = RefreshOutputs;
    type Entity = Owner;
    type Action = WorthQueryPreserveOutput;
    type Cardinality = WorthQueryExactlyOneOutput;
    const NAME: &'static str = "owner";
}
impl ApplicationMutationOutputContract<Schema> for RefreshOutputs {
    const ROLES: &'static [ApplicationMutationOutputRoleDescriptor] = &[PreservedOwner::DESCRIPTOR];
}

const FAMILY: &str = "coupled-ledger.output";
const APPLICABILITY: &[WorthQueryProducerApplicability] = &[
    WorthQueryProducerApplicability::new(FAMILY, WorthQueryProducerLifecyclePosture::Initial),
    WorthQueryProducerApplicability::new(FAMILY, WorthQueryProducerLifecyclePosture::Preserve),
];

pub struct OutputFamily;
impl WorthQueryProducerOutputFamily<Schema> for OutputFamily {
    type Source = ReadOwnerBinding;
    type Entity = Owner;
    const IDENTITY: &'static str = FAMILY;
    const SUPPORTED: &'static [WorthQueryProducerApplicability] = APPLICABILITY;

    fn profile_kind(_: &OwnerView) -> &'static str {
        FAMILY
    }
}

#[derive(Clone)]
pub struct Demand(pub u64);
impl WorthQueryApplicationOutputDemand<Schema> for Demand {
    type OutputFamily = OutputFamily;

    fn source_intent(&self) -> ReadOwner {
        ReadOwner { owner: self.0 }
    }
}

#[derive(WorthQueryProducer)]
#[worth_query(schema = Schema, identity = "coupled-ledger.refresh", operation = RefreshBinding,
    family = OutputFamily, provider = RefreshHandler, role = PreservedOwner,
    reuse = "exact-source", applicability = APPLICABILITY)]
pub struct Producer;

pub struct RefreshHandler;
impl WorthQueryApplicationProducerProvider<Schema, Producer> for RefreshHandler {
    type DenialValue = WorthQueryUndeclaredProducerDenial;
    const SEMANTIC_IDENTITY: &'static str = "coupled-ledger.refresh";

    fn operation_input(&self, owner: &OwnerView) -> Refresh {
        Refresh {
            owner: owner.id,
            value: owner.input.value,
        }
    }

    fn idempotency_key(&self, _: &OwnerView, identity: &[u8; 32]) -> u64 {
        u64::from_le_bytes(identity[..8].try_into().unwrap())
    }
}

impl OperationHandler<Schema, RefreshBinding> for RefreshHandler {
    fn decide(
        &self,
        intent: &Refresh,
        reader: &mut DecisionReader<'_, '_, '_, Schema, RefreshBinding>,
    ) -> Result<Target<Owner>, Failure> {
        let owner = reader
            .resolve_entity(OwnerRow::COL.id, intent.owner)
            .map_err(execution)?;
        reader
            .field(&owner, OutputRow::COL.value)
            .map_err(execution)?;
        reader.mutation_target(&owner).map_err(execution)
    }

    fn build_candidate(
        &self,
        intent: &Refresh,
        target: Target<Owner>,
        writer: &mut CandidateWriter<'_, Schema, RefreshBinding>,
    ) -> Result<(), Failure> {
        let owner = writer.projected_entity(&target).map_err(execution)?;
        writer
            .write_field(&owner, OutputRow::COL.value, intent.value)
            .map_err(execution)?;
        writer
            .preserve_output::<PreservedOwner>(&owner)
            .map_err(execution)
    }
}
