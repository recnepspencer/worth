pub use worth_query_execution::facade::primary_graph::HandlerFailure;
use worth_query_decl::facade::application_schema::fragment::RecordSelection;
use worth_query_decl::facade::application_schema::fragment::select_field;
use crate::domain_computation::primary_graph::output_lineage::ownership_oracle::optional_aspects::*;
use crate::domain_computation::primary_graph::output_lineage::ownership_oracle::fixture_values::outcome::PlanarAdjustmentResult;
use crate::domain_computation::primary_graph::output_lineage::ownership_oracle::fixture_values::PlanarMutationDenial;
use crate::domain_computation::primary_graph::output_lineage::ownership_oracle::fixture_values::positive_length::PositiveLength;
pub use worth_query_decl::facade::worth_query_structured_value_binding;
macro_rules! input {
    ($input:ident, $binding:ident, $keep:literal, $identity:literal) => {
        #[derive(Clone, Debug, serde::Serialize)]
        pub struct $input { pub scope_key: String, pub incomplete: bool }
        worth_query_structured_value_binding!(pub $binding for $input { identity: $identity });
        impl<Schema: BirthSchema> ApplicationMutationIntent<Schema> for $input {
            type Binding = Binding<Schema, $keep>;
            fn input(&self) -> &Self { self }
            fn scope_binding(&self) -> PlanarMutationScope { PlanarMutationScope::new(select_field::<_, _, _, String, _, _>(TopologyRecords, Body, PlanarPosition, "BodyKey"), self.scope_key.clone()) }
        }
    };
}
input!(
    Input,
    InputBinding,
    false,
    "worth.query.test.optional-birth-input.v1"
);
input!(
    KeepInput,
    KeepInputBinding,
    true,
    "worth.query.test.optional-keep-input.v1"
);
worth_query_operation!(pub Produce for Schema: BirthSchema, input InputBinding);
worth_query_operation_reads!(Produce => [Body, BodyKey, SourceContent, OutputNode, PresentNode, FieldlessNode, StrictNode, Incidence]);
worth_query_operation_writes!(Produce => [Value, Extra, SourceContent]);
worth_query_operation_creates!(Produce => [OutputNode, PresentNode, FieldlessNode, StrictNode]);
worth_query_operation_links!(Produce => [Incidence]);
worth_query_operation!(pub OrdinaryProduce for Schema: BirthSchema, input InputBinding);
worth_query_operation_reads!(OrdinaryProduce => [Body, BodyKey, SourceContent, OutputNode, PresentNode, FieldlessNode, StrictNode, Incidence]);
worth_query_operation_writes!(OrdinaryProduce => [Value, Extra]);
worth_query_operation_creates!(OrdinaryProduce => [OutputNode, PresentNode, FieldlessNode, StrictNode]);
worth_query_operation_links!(OrdinaryProduce => [Incidence]);
worth_query_operation!(pub KeepProduce for Schema: BirthSchema, input KeepInputBinding);
worth_query_operation_reads!(KeepProduce => [Value, Note, Body, BodyKey, PositionY, SourceContent, OutputNode, PresentNode, FieldlessNode, StrictNode, Incidence]);
worth_query_operation_writes!(KeepProduce => [Value, Extra, PositionY]);
worth_query_operation_creates!(KeepProduce => [OutputNode, PresentNode, FieldlessNode, StrictNode]);
worth_query_operation_links!(KeepProduce => [Incidence]);
pub struct OrdinaryBinding<Schema>(PhantomData<fn() -> Schema>);
pub struct Binding<Schema, const KEEP: bool>(PhantomData<fn() -> Schema>);
pub struct Decision<Schema> {
    pub source: Option<WorthQueryInvariantMutationTarget<Schema, Body>>,
    pub node: Option<WorthQueryInvariantMutationTarget<Schema, OutputNode>>,
    pub present: Option<WorthQueryInvariantMutationTarget<Schema, PresentNode>>,
    pub fieldless: Option<WorthQueryInvariantMutationTarget<Schema, FieldlessNode>>,
    pub strict: Option<WorthQueryInvariantMutationTarget<Schema, StrictNode>>,
}
macro_rules! binding {
    ($binding:ty, $keep:literal, $input:ty, $input_binding:ty, $operation:ty, $outputs:ty, $identity:expr) => {
        impl<Schema: BirthSchema> ApplicationMutationBinding<Schema> for $binding {
            type Input = $input;
            type InputBinding = $input_binding;
            type Result = PlanarAdjustmentResult;
            type ResultBinding = PlanarMutationResultBinding;
            type IdempotencyKey = u64;
            type Operation = $operation;
            type Decision = Decision<Schema>;
            type Denial = PlanarMutationDenial;
            type DenialBinding = PlanarMutationDenialBinding;
            type Output = $outputs;
            type ScopeBinding = PlanarMutationScope;
            type PrincipalBinding = ConsumerPrincipalBinding;
            type Mapping = ExternalPrincipalMapping;
            type Principal = Principal;
            type PrincipalIdentity = u64;
            type PrincipalIdentityBinding = U64ApplicationValueBinding;
            type SourceExpectation = ApplicationQueryMutationSource<PlanarQuery>;
            const IDENTITY: &'static str = $identity;
            const HANDLER_IDENTITY: &'static str = Self::IDENTITY;
            const IDEMPOTENCY_IDENTITY: &'static str = Self::IDENTITY;

            fn scope_field() -> BodyKey {
                select_field::<_, _, _, String, _, _>(
                    TopologyRecords,
                    Body,
                    PlanarPosition,
                    "BodyKey",
                )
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
    };
}
binding!(Binding<Schema, false>, false, Input, InputBinding, Produce, BirthOutputs, "worth.query.test.optional-birth.v1");
binding!(
    OrdinaryBinding<Schema>,
    false,
    Input,
    InputBinding,
    OrdinaryProduce,
    BirthOutputs,
    "worth.query.test.optional-ordinary-birth.v1"
);
binding!(Binding<Schema, true>, true, KeepInput, KeepInputBinding, KeepProduce, KeepOutputs, "worth.query.test.optional-keep.v1");
pub struct Handler;

impl<Schema: BirthSchema> OperationHandler<Schema, Binding<Schema, true>> for Handler {
    fn decide(
        &self,
        input: &KeepInput,
        reader: &mut DecisionReader<'_, '_, '_, Schema, Binding<Schema, true>>,
    ) -> Result<Decision<Schema>, HandlerFailure<PlanarMutationDenial>> {
        let result = (|| {
            crate::domain_computation::primary_graph::output_lineage::ownership_oracle::optional_aspects::tracked_reads::preserve(reader, &input.scope_key)?;
            let node = reader.prior_output::<Binding<Schema, false>, BornNode<Schema>>()?;
            let _note = reader.field(
                &node,
                select_field::<_, _, _, String, _, _>(NodeRecords, OutputNode, NodeFacts, "Note"),
            )?;
            let present = reader.prior_output::<Binding<Schema, false>, BornPresent<Schema>>()?;
            let source = if Schema::RENEW_OUTPUT {
                let value = reader.field(
                    &present,
                    select_field::<NodeRecords, PresentNode, PresentFacts, String, _, _>(
                        NodeRecords,
                        PresentNode,
                        PresentFacts,
                        "Value",
                    ),
                )?;
                assert!(matches!(
                    value.as_deref(),
                    Some("native-present" | "native-changed")
                ));
                let root = reader
                    .resolve_entity(
                        select_field::<_, _, _, String, _, _>(
                            TopologyRecords,
                            Body,
                            PlanarPosition,
                            "BodyKey",
                        ),
                        input.scope_key.clone(),
                    )
                    .map_err(HandlerExecutionDenial::new)?;
                let y = reader
                    .field(
                        &root,
                        select_field::<_, _, _, <PositionY as RecordSelection>::Value, _, _>(
                            TopologyRecords,
                            Body,
                            PlanarPosition,
                            "PositionY",
                        ),
                    )?
                    .expect("the actual query input has its Required ordinate");
                assert!(matches!(PositiveLength::get(&y), 1 | 2));
                Some(reader.mutation_target(&root)?)
            } else {
                None
            };
            let fieldless =
                reader.prior_output::<Binding<Schema, false>, BornFieldless<Schema>>()?;
            let strict = reader.prior_output::<Binding<Schema, false>, BornStrict<Schema>>()?;
            let incidence = reader
                .relations_from(Incidence::reference(), &node)
                .map_err(HandlerExecutionDenial::new)?;
            assert_eq!(
                incidence.len(),
                1,
                "the actual birth incidence remains complete before Preserve"
            );
            assert!(
                incidence[0].to() == &fieldless,
                "incidence retains its actual endpoint"
            );
            Ok::<_, HandlerExecutionDenial>(Decision {
                source,
                node: Some(reader.mutation_target(&node)?),
                present: Some(reader.mutation_target(&present)?),
                fieldless: Some(reader.mutation_target(&fieldless)?),
                strict: Some(reader.mutation_target(&strict)?),
            })
        })();
        match result {
            Ok(value) => Ok(value),
            Err(stop) => Err(HandlerFailure::Execution(stop)),
        }
    }

    fn build_candidate(
        &self,
        _: &KeepInput,
        decision: Decision<Schema>,
        writer: &mut CandidateWriter<'_, Schema, Binding<Schema, true>>,
    ) -> Result<PlanarAdjustmentResult, HandlerFailure<PlanarMutationDenial>> {
        let result = (|| {
            if Schema::RENEW_OUTPUT {
                let target = writer
                    .projected_entity(decision.present.as_ref().unwrap())
                    .map_err(HandlerExecutionDenial::new)?;
                writer
                    .write_field(
                        &target,
                        select_field::<_, _, _, String, _, _>(
                            NodeRecords,
                            PresentNode,
                            PresentFacts,
                            "Value",
                        ),
                        "native-changed".to_owned(),
                    )
                    .map_err(HandlerExecutionDenial::new)?;
                // This is an actual PlanarQuery input. Unlike a handler-only
                // field, its original SourceFieldRevision cannot be rebased
                // past P2's effect. P3 must read the fresh ordinary source.
                let root = writer
                    .projected_entity(decision.source.as_ref().unwrap())
                    .map_err(HandlerExecutionDenial::new)?;
                writer
                    .write_field(
                        &root,
                        select_field::<_, _, _, <PositionY as RecordSelection>::Value, _, _>(
                            TopologyRecords,
                            Body,
                            PlanarPosition,
                            "PositionY",
                        ),
                        PositiveLength::new(2).unwrap(),
                    )
                    .map_err(HandlerExecutionDenial::new)?;
            }
            writer
                .preserve_output::<KeptNode<Schema>>(
                    &writer
                        .projected_entity(decision.node.as_ref().unwrap())
                        .map_err(HandlerExecutionDenial::new)?,
                )
                .map_err(HandlerExecutionDenial::new)?;
            writer
                .preserve_output::<KeptPresent<Schema>>(
                    &writer
                        .projected_entity(decision.present.as_ref().unwrap())
                        .map_err(HandlerExecutionDenial::new)?,
                )
                .map_err(HandlerExecutionDenial::new)?;
            writer
                .preserve_output::<KeptFieldless<Schema>>(
                    &writer
                        .projected_entity(decision.fieldless.as_ref().unwrap())
                        .map_err(HandlerExecutionDenial::new)?,
                )
                .map_err(HandlerExecutionDenial::new)?;
            writer
                .preserve_output::<KeptStrict<Schema>>(
                    &writer
                        .projected_entity(decision.strict.as_ref().unwrap())
                        .map_err(HandlerExecutionDenial::new)?,
                )
                .map_err(HandlerExecutionDenial::new)?;
            Ok::<_, HandlerExecutionDenial>(())
        })();
        match result {
            Ok(()) => Ok(PlanarAdjustmentResult {
                changed_vertices: 0,
            }),
            Err(stop) => Err(HandlerFailure::Execution(stop)),
        }
    }
}
pub fn declare<Schema: BirthSchema>(
    schema: ApplicationSchemaDeclarationBuilder<Schema>,
) -> ApplicationSchemaDeclarationBuilder<Schema> {
    macro_rules! declare_operation {
        ($schema:expr, $operation:ident, $binding:ty) => {{
            let schema = $schema;
            let op = $operation::reference::<Schema>();
            schema
                .operation(op.definition().no_external_effect().no_aftermath().finish())
                .operation_projection_work_budget(op, 64)
                .operation_read_entity(op, Body::reference())
                .operation_read_field(
                    op,
                    select_field::<_, _, _, String, _, _>(
                        TopologyRecords,
                        Body,
                        PlanarPosition,
                        "BodyKey",
                    ),
                )
                .operation_read_field(
                    op,
                    select_field::<_, _, _, <SourceContent as RecordSelection>::Value, _, _>(
                        TopologyRecords,
                        Body,
                        SourceNotes,
                        "SourceContent",
                    ),
                )
                .operation_read_field(
                    op,
                    select_field::<_, _, _, <SourceSelection as RecordSelection>::Value, _, _>(
                        TopologyRecords,
                        Body,
                        SourceNotes,
                        "SourceSelection",
                    ),
                )
                .operation_read_entity(op, OutputNode::reference())
                .operation_read_entity(op, PresentNode::reference())
                .operation_read_entity(op, FieldlessNode::reference())
                .operation_read_entity(op, StrictNode::reference())
                .operation_read_relation(op, Incidence::reference())
                .operation_create(op, OutputNode::reference())
                .operation_create(op, PresentNode::reference())
                .operation_create(op, FieldlessNode::reference())
                .operation_create(op, StrictNode::reference())
                .operation_write(
                    op,
                    select_field::<NodeRecords, PresentNode, PresentFacts, String, _, _>(
                        NodeRecords,
                        PresentNode,
                        PresentFacts,
                        "Value",
                    ),
                )
                .operation_write(
                    op,
                    select_field::<NodeRecords, StrictNode, StrictFacts, String, _, _>(
                        NodeRecords,
                        StrictNode,
                        StrictFacts,
                        "Extra",
                    ),
                )
                .operation_link(op, Incidence::reference())
                .application_mutation_binding::<$binding>()
        }};
    }
    let schema = declare_operation!(
        declare_operation!(declare_operation!(schema, OrdinaryProduce, OrdinaryBinding<Schema>), Produce, Binding<Schema, false>),
        KeepProduce,
        Binding<Schema, true>
    )
    .operation_read_field(KeepProduce::reference(), select_field::<NodeRecords, OutputNode, NodeFacts, String, _, _>(NodeRecords, OutputNode, NodeFacts, "Note"))
    .operation_write(Produce::reference(), select_field::<_, _, _, <SourceContent as RecordSelection>::Value, _, _>(TopologyRecords, Body, SourceNotes, "SourceContent"))
    .operation_write(Produce::reference(), select_field::<_, _, _, <SourceSelection as RecordSelection>::Value, _, _>(TopologyRecords, Body, SourceNotes, "SourceSelection"));
    if Schema::RENEW_OUTPUT {
        schema
            .operation_read_field(
                KeepProduce::reference(),
                select_field::<NodeRecords, PresentNode, PresentFacts, String, _, _>(
                    NodeRecords,
                    PresentNode,
                    PresentFacts,
                    "Value",
                ),
            )
            .operation_read_field(
                KeepProduce::reference(),
                select_field::<_, _, _, <PositionY as RecordSelection>::Value, _, _>(
                    TopologyRecords,
                    Body,
                    PlanarPosition,
                    "PositionY",
                ),
            )
            .operation_write(
                KeepProduce::reference(),
                select_field::<_, _, _, <PositionY as RecordSelection>::Value, _, _>(
                    TopologyRecords,
                    Body,
                    PlanarPosition,
                    "PositionY",
                ),
            )
    } else {
        schema
    }
}

#[path = "birth/mod.rs"]
pub mod birth;
