use super::*;
use crate::storage_model::{Geometry, PlanarPosition, TopologyRecords};
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::application_schema::fragment::RecordSelection;

use worth_query_host::facade::primary_graph::{
    CandidateWriter, DecisionReader, HandlerExecutionDenial, HandlerFailure, OperationHandler,
    WorthQueryInvariantMutationTarget, WorthQueryOperationDurableCapability,
};

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize)]
pub struct FinalPlanarPreserve {
    pub scope_key: String,
    pub output_key: String,
    pub value: worth_query_consumer_values::PositiveLength,
}

worth_query_structured_value_binding!(pub FinalPlanarPreserveInputBinding for FinalPlanarPreserve {
    identity: "worth.query.certification.final-planar-preserve-input.v1"
});
worth_query_operation!(pub PreserveFinalPlanarOutput for Schema: TopologySchemaBinding, input FinalPlanarPreserveInputBinding;
    access {
        read_entities: [Body]; read_fields: [select_field::<_, _, _, String, _, _>(TopologyRecords, Body, PlanarPosition, "BodyKey"), select_field::<_, _, _, <PositionY as RecordSelection>::Value, _, _>(TopologyRecords, Body, PlanarPosition, "PositionY"), select_field::<_, _, _, <Length as RecordSelection>::Value, _, _>(TopologyRecords, Body, Geometry, "Length")];
        read_relations: [PlanarSuccessor]; writes: [select_field::<_, _, _, <PositionY as RecordSelection>::Value, _, _>(TopologyRecords, Body, PlanarPosition, "PositionY"), select_field::<_, _, _, <Length as RecordSelection>::Value, _, _>(TopologyRecords, Body, Geometry, "Length")];
    }
);

pub struct FinalPlanarPreserveOutputs;

/// The final ring's anchor, which a preserving edit keeps.
pub struct FinalPreservedAnchorOutput<Schema>(PhantomData<fn() -> Schema>);

impl<Schema: TopologySchemaBinding> WorthQueryApplicationOutputRole for FinalPreservedAnchorOutput<Schema> {
    type Schema = Schema;
    type Contract = FinalPlanarPreserveOutputs;
    type Entity = Body;
    type Action = WorthQueryPreserveOutput;
    type Cardinality = WorthQueryExactlyOneOutput;
    const NAME: &'static str = "anchor";
}

/// The other final-ring vertices a preserving edit keeps, one member each.
pub struct FinalPreservedOutputs<Schema>(PhantomData<fn() -> Schema>);

impl<Schema: TopologySchemaBinding> WorthQueryApplicationOutputRoleFamily for FinalPreservedOutputs<Schema> {
    type Schema = Schema;
    type Contract = FinalPlanarPreserveOutputs;
    type Entity = Body;
    const PREFIX: &'static str = "preserved.";
    const POSTURES: ApplicationMutationOutputPostureSet = ApplicationMutationOutputPostureSet::PRESERVE;
    const MINIMUM: usize = 0;
}

impl<Schema: TopologySchemaBinding> ApplicationMutationOutputContract<Schema> for FinalPlanarPreserveOutputs {
    const ROLES: &'static [ApplicationMutationOutputRoleDescriptor] =
        &[<FinalPreservedAnchorOutput<Schema> as WorthQueryApplicationDeclaredOutputRole>::DESCRIPTOR];
    const ROLE_FAMILIES: &'static [ApplicationMutationOutputRoleFamilyDescriptor] =
        &[<FinalPreservedOutputs<Schema> as WorthQueryApplicationDeclaredOutputRoleFamily>::DESCRIPTOR];
}

pub struct FinalPlanarPreserveBinding<Schema>(PhantomData<fn() -> Schema>);

impl<Schema: TopologySchemaBinding> ApplicationMutationBinding<Schema> for FinalPlanarPreserveBinding<Schema> {
    type Input = FinalPlanarPreserve;
    type InputBinding = FinalPlanarPreserveInputBinding;
    type Result = worth_query_consumer_values::PlanarAdjustmentResult;
    type ResultBinding = PlanarMutationResultBinding;
    type IdempotencyKey = u64;
    type Operation = PreserveFinalPlanarOutput;
    type Decision = [WorthQueryInvariantMutationTarget<Schema, Body>; 3];
    type Denial = worth_query_consumer_values::PlanarMutationDenial;
    type DenialBinding = PlanarMutationDenialBinding;
    type Output = FinalPlanarPreserveOutputs;
    type ScopeBinding = PlanarMutationScope;
    type PrincipalBinding = ConsumerPrincipalBinding;
    type Mapping = ExternalPrincipalMapping;
    type Principal = Principal;
    type PrincipalIdentity = u64;
    type PrincipalIdentityBinding = U64ApplicationValueBinding;
    type SourceExpectation = ApplicationQueryMutationSource<PlanarQuery>;

    const IDENTITY: &'static str = "worth.query.certification.final-planar-preserve.v1";
    const HANDLER_IDENTITY: &'static str = "worth.query.certification.final-planar-preserve-handler.v1";
    const IDEMPOTENCY_IDENTITY: &'static str = "worth.query.certification.final-planar-preserve-command.v1";

    fn scope_field() -> BodyKey {
        select_field::<_, _, _, String, _, _>(TopologyRecords, Body, PlanarPosition, "BodyKey")
    }

    fn principal_binding() -> ApplicationPrincipalBindingRef<
        Schema,
        ConsumerPrincipalBinding,
        ExternalPrincipalMapping,
        Principal,
        u64,
        U64ApplicationValueBinding,
    > {
        ConsumerPrincipalBinding::reference()
    }
}

impl<Schema: TopologySchemaBinding> ApplicationMutationIntent<Schema> for FinalPlanarPreserve {
    type Binding = FinalPlanarPreserveBinding<Schema>;

    fn input(&self) -> &Self {
        self
    }

    fn scope_binding(&self) -> PlanarMutationScope {
        PlanarMutationScope::new(
            select_field::<_, _, _, String, _, _>(TopologyRecords, Body, PlanarPosition, "BodyKey"),
            self.scope_key.clone(),
        )
    }
}

pub struct FinalPlanarPreserveHandler;

impl<Schema: TopologySchemaBinding> OperationHandler<Schema, FinalPlanarPreserveBinding<Schema>>
    for FinalPlanarPreserveHandler
{
    fn declared_durable_capabilities() -> Option<&'static [WorthQueryOperationDurableCapability]> {
        Some(&[WorthQueryOperationDurableCapability::RelationalMutation])
    }

    fn decide(
        &self,
        input: &FinalPlanarPreserve,
        reader: &mut DecisionReader<'_, '_, '_, Schema, FinalPlanarPreserveBinding<Schema>>,
    ) -> Result<
        [WorthQueryInvariantMutationTarget<Schema, Body>; 3],
        HandlerFailure<worth_query_consumer_values::PlanarMutationDenial>,
    > {
        let preserve_family = reader
            .prior_output_family_if_present::<FinalPlanarPreserveBinding<Schema>, FinalPreservedOutputs<Schema>>();
        // The initial output's optional roles read as values: its closing
        // vertex is present and its auxiliary role is absent.
        let mut initial_closing = None;
        let anchor = match preserve_family {
            Ok(Some(_)) => {
                reader.prior_output::<FinalPlanarPreserveBinding<Schema>, FinalPreservedAnchorOutput<Schema>>()
            }
            Ok(None) => {
                match reader
                    .prior_output_family_if_present::<FinalPlanarMutationBinding<Schema>, FinalCreatedOutputs<Schema>>()
                {
                    Ok(Some(_)) => {
                        match (
                            reader.prior_output::<FinalPlanarMutationBinding<Schema>, FinalClosingOutput<Schema>>(),
                            reader.prior_output::<FinalPlanarMutationBinding<Schema>, FinalAuxiliaryOutput<Schema>>(),
                        ) {
                            (Ok(Some(closing)), Ok(None)) => initial_closing = Some(closing),
                            (Err(error), _) | (_, Err(error)) => return Err(HandlerFailure::Execution(error)),
                            _ => {
                                return Err(HandlerFailure::Domain(
                                    worth_query_consumer_values::PlanarMutationDenial::UnexpectedCurrentOutput,
                                ))
                            }
                        }
                        reader.prior_output::<FinalPlanarMutationBinding<Schema>, FinalAnchorOutput<Schema>>()
                    }
                    Ok(None) => {
                        return Err(HandlerFailure::Domain(
                            worth_query_consumer_values::PlanarMutationDenial::CurrentOutputMissing,
                        ))
                    }
                    Err(error) => return Err(HandlerFailure::Execution(error)),
                }
            }
            Err(error) => return Err(HandlerFailure::Execution(error)),
        };
        let anchor = match anchor {
            Ok(anchor) => anchor,
            Err(error) => return Err(HandlerFailure::Execution(error)),
        };
        let second = match reader.related_one(PlanarSuccessor::reference(), &anchor) {
            Ok(second) => second,
            Err(error) => return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(error))),
        };
        let third = match reader.related_one(PlanarSuccessor::reference(), &second) {
            Ok(third) => third,
            Err(error) => return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(error))),
        };
        let closure = match reader.related_one(PlanarSuccessor::reference(), &third) {
            Ok(closure) => closure,
            Err(error) => return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(error))),
        };
        if closure != anchor {
            return Err(HandlerFailure::Domain(
                worth_query_consumer_values::PlanarMutationDenial::UnexpectedSuccessor,
            ));
        }
        if initial_closing.is_some_and(|closing| closing != third) {
            return Err(HandlerFailure::Domain(
                worth_query_consumer_values::PlanarMutationDenial::UnexpectedCurrentOutput,
            ));
        }
        let entities = [anchor, second, third];
        let keys = [
            input.output_key.clone(),
            format!("{}:b", input.output_key),
            format!("{}:c", input.output_key),
        ];
        for (entity, key) in entities.iter().zip(&keys) {
            match reader.field(
                entity,
                select_field::<_, _, _, String, _, _>(TopologyRecords, Body, PlanarPosition, "BodyKey"),
            ) {
                Ok(Some(actual)) if actual == *key => {}
                Ok(_) => {
                    return Err(HandlerFailure::Domain(
                        worth_query_consumer_values::PlanarMutationDenial::UnexpectedCurrentOutput,
                    ))
                }
                Err(error) => return Err(HandlerFailure::Execution(error)),
            }
            for result in [
                reader
                    .field(
                        entity,
                        select_field::<_, _, _, <PositionY as RecordSelection>::Value, _, _>(
                            TopologyRecords,
                            Body,
                            PlanarPosition,
                            "PositionY",
                        ),
                    )
                    .map(|_| ()),
                reader
                    .field(
                        entity,
                        select_field::<_, _, _, <Length as RecordSelection>::Value, _, _>(
                            TopologyRecords,
                            Body,
                            Geometry,
                            "Length",
                        ),
                    )
                    .map(|_| ()),
            ] {
                if let Err(error) = result {
                    return Err(HandlerFailure::Execution(error));
                }
            }
        }
        let targets = entities.map(|entity| reader.mutation_target(&entity));
        match targets {
            [Ok(first), Ok(second), Ok(third)] => Ok([first, second, third]),
            [Err(error), _, _] | [_, Err(error), _] | [_, _, Err(error)] => Err(HandlerFailure::Execution(error)),
        }
    }

    fn build_candidate(
        &self,
        input: &FinalPlanarPreserve,
        decision: [WorthQueryInvariantMutationTarget<Schema, Body>; 3],
        writer: &mut CandidateWriter<'_, Schema, FinalPlanarPreserveBinding<Schema>>,
    ) -> Result<
        worth_query_consumer_values::PlanarAdjustmentResult,
        HandlerFailure<worth_query_consumer_values::PlanarMutationDenial>,
    > {
        let base_y = worth_query_consumer_values::PositiveLength::get(&input.value);
        let Some(next_y) = base_y.checked_add(1) else {
            return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                std::io::Error::other("final output ordinate exceeds its value binding"),
            )));
        };
        let keys = [
            input.output_key.clone(),
            format!("{}:b", input.output_key),
            format!("{}:c", input.output_key),
        ];
        for (index, target) in decision.iter().enumerate() {
            let entity = match writer.projected_entity(target) {
                Ok(entity) => entity,
                Err(error) => return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(error))),
            };
            let y = if index == 2 { next_y } else { base_y };
            for result in [
                writer.write_field(
                    &entity,
                    select_field::<_, _, _, <PositionY as RecordSelection>::Value, _, _>(
                        TopologyRecords,
                        Body,
                        PlanarPosition,
                        "PositionY",
                    ),
                    worth_query_consumer_values::PositiveLength::new(y).unwrap(),
                ),
                writer.write_field(
                    &entity,
                    select_field::<_, _, _, <Length as RecordSelection>::Value, _, _>(
                        TopologyRecords,
                        Body,
                        Geometry,
                        "Length",
                    ),
                    input.value,
                ),
            ] {
                if let Err(error) = result {
                    return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(error)));
                }
            }
            let preserved = if index == 0 {
                writer.preserve_output::<FinalPreservedAnchorOutput<Schema>>(&entity)
            } else {
                writer.preserve_member::<FinalPreservedOutputs<Schema>>(&keys[index], &entity)
            };
            if let Err(error) = preserved {
                return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(error)));
            }
        }
        Ok(worth_query_consumer_values::PlanarAdjustmentResult { changed_vertices: 1 })
    }
}

pub struct PlanarFinalPreserveProducer<Schema>(PhantomData<fn() -> Schema>);

impl<Schema: TopologySchemaBinding> WorthQueryApplicationProducerProvider<Schema, PlanarFinalPreserveProducer<Schema>>
    for PlanarFinalOutputProvider
{
    type DenialValue = WorthQueryUndeclaredProducerDenial;
    const SEMANTIC_IDENTITY: &'static str = "worth.query.certification.planar-final-preserve-provider.v1";

    fn operation_input(&self, source: &PlanarReadResult) -> FinalPlanarPreserve {
        let initial =
            <Self as WorthQueryApplicationProducerProvider<Schema, PlanarFinalOutputProducer<Schema>>>::operation_input(
                self, source,
            );
        FinalPlanarPreserve {
            scope_key: initial.scope_key,
            output_key: initial.output_key,
            value: initial.value,
        }
    }

    fn idempotency_key(&self, source: &PlanarReadResult, identity: &[u8; 32]) -> u64 {
        <Self as WorthQueryApplicationProducerProvider<Schema, PlanarFinalOutputProducer<Schema>>>::idempotency_key(
            self, source, identity,
        )
    }
}

impl<Schema: TopologySchemaBinding> WorthQueryApplicationProducerBinding<Schema>
    for PlanarFinalPreserveProducer<Schema>
{
    type Operation = FinalPlanarPreserveBinding<Schema>;
    type OutputFamily = PlanarFinalOutputFamily;
    type Provider = PlanarFinalOutputProvider;

    type OutputRole = FinalPreservedAnchorOutput<Schema>;

    const IDENTITY: &'static str = "worth.query.certification.planar-final-preserve-producer.v1";
    const APPLICABILITY: &'static [WorthQueryProducerApplicability] = &[PRESERVE];
    const REQUIRED_INVARIANTS: &'static [WorthQueryProducerInvariantRequirement] =
        &[WorthQueryProducerInvariantRequirement::new(
            "PositivePlanarTurn",
            1,
            0,
            ApplicationInvariantExecutionPoint::CommitBoundary,
        )];
    const REUSE_POLICY: &'static str = "exact-source";
    const INPUT_REUSE: Option<WorthQueryProducerInputReuseContract> = Some(
        WorthQueryProducerInputReuseContract::canonical_bitwise(WorthQueryDecisionContextDependencies::NONE),
    );
}

impl worth_query_decl::facade::application_schema::OperationWrites<PreserveFinalPlanarOutput> for PositionY {}
impl worth_query_decl::facade::application_schema::OperationWrites<PreserveFinalPlanarOutput> for Length {}
