//! The anchored output's two phases, each a program-bound producer that
//! captures its inputs (`anchors`) before it decides. The Preserve's
//! projection work is bounded, so a capture can exhaust it.
use super::*;

/// The Preserve's projection work budget: every capture the courts register
/// fits within it except one that resolves until it is spent.
pub const PRESERVE_WORK: usize = 256;

type Scope = ApplicationMutationFieldScope<
    <ModelFactsRow as worth_query_decl::facade::application_schema::fragment::RecordColumnMember<
        { worth_query_decl::facade::application_schema::fragment::column_member("modelkey") },
    >>::Selector,
>;
type Data<Captured> = WorthQueryCapturedProducerInputs<Schema, super::Capture, Captured>;

fn member_key() -> MemberKey {
    select_field(Storage, Member, MemberFacts, "MemberKey")
}

macro_rules! anchored_phase {
    ($identity:literal, $posture:ident, $role:ident) => {
        #[derive(Clone, Debug, WorthValue)]
        #[worth_value(crate = "worth_query_decl::facade::application_schema")]
        pub struct Input {
            pub key: String,
            pub value: u64,
        }
        worth_query_structured_value_binding!(pub InputBinding for Input { identity: $identity });
        pub struct Binding;
        impl ApplicationMutationBinding<Schema> for Binding {
            type Input = Input;
            type InputBinding = InputBinding;
            type Result = edit::Edited;
            type ResultBinding = edit::ResultBinding;
            type IdempotencyKey = u64;
            type Operation = Operation;
            type Decision = Decision;
            type Denial = edit::Denial;
            type DenialBinding = edit::DenialBinding;
            type Output = Outputs;
            type ScopeBinding = Scope;
            type PrincipalBinding = Actor;
            type Mapping = Mapping;
            type Principal = Principal;
            type PrincipalIdentity = u64;
            type PrincipalIdentityBinding = U64ApplicationValueBinding;
            type SourceExpectation = ApplicationQueryMutationSource<query::model::Query>;
            const IDENTITY: &'static str = $identity;
            const HANDLER_IDENTITY: &'static str = $identity;
            const IDEMPOTENCY_IDENTITY: &'static str = $identity;
            const WORKFLOW_POSTURE: WorkflowPosture<Schema> = WorkflowPosture::Program;
            fn scope_field() -> <ModelFactsRow as worth_query_decl::facade::application_schema::fragment::RecordColumnMember<{ worth_query_decl::facade::application_schema::fragment::column_member("modelkey") }>>::Selector {
                ModelFactsRow::COL.modelkey
            }
            fn principal_binding() -> ApplicationPrincipalBindingRef<
                Schema,
                Actor,
                Mapping,
                Principal,
                u64,
                U64ApplicationValueBinding,
            > {
                Actor::reference()
            }
        }
        impl ApplicationMutationIntent<Schema> for Input {
            type Binding = Binding;
            fn input(&self) -> &Self {
                self
            }
            fn scope_binding(&self) -> Scope {
                Scope::new(ModelFactsRow::COL.modelkey, self.key.clone())
            }
        }
        pub struct Provider;
        pub struct Producer;
        impl WorthQueryApplicationProducerBinding<Schema> for Producer {
            type Operation = Binding;
            type OutputFamily = super::super::Family;
            type Provider = Provider;
            type OutputRole = $role;
            const IDENTITY: &'static str = $identity;
            const APPLICABILITY: &'static [WorthQueryProducerApplicability] =
                &[WorthQueryProducerApplicability::new(
                    super::super::PROFILE,
                    WorthQueryProducerLifecyclePosture::$posture,
                )];
            const REQUIRED_INVARIANTS: &'static [WorthQueryProducerInvariantRequirement] = &[];
            const OWNERSHIP: ProducerPublicationOwnership =
                ProducerPublicationOwnership::SourceScopeCascade;
            const REUSE_POLICY: &'static str = "exact-source";
            const INPUT_REUSE: Option<WorthQueryProducerInputReuseContract> =
                Some(WorthQueryProducerInputReuseContract::canonical_bitwise(
                    WorthQueryDecisionContextDependencies::SCOPE,
                ));
            fn input_capture() -> Option<WorthQueryProducerInputCaptureContract<Schema>> {
                Some(WorthQueryProducerInputCaptureContract::new::<super::super::Capture>())
            }
        }
        impl WorthQueryApplicationProducerProvider<Schema, Producer> for Provider {
            type DenialValue = WorthQueryUndeclaredProducerDenial;
            const SEMANTIC_IDENTITY: &'static str = $identity;
            fn operation_input(&self, row: &query::Row) -> Input {
                Input {
                    key: row.key.clone(),
                    value: row.value,
                }
            }
            fn idempotency_key(&self, _: &query::Row, identity: &[u8; 32]) -> u64 {
                u64::from_le_bytes(identity[..8].try_into().unwrap())
            }
        }
        pub struct Handler;
        impl WorthQueryProducerInputCaptureHandler<Schema, Producer, super::super::Capture>
            for Handler
        {
            type Captured = super::super::anchors::Captured;
            fn capture_inputs(
                &self,
                _: &Input,
                reader: &mut WorthQueryProducerInputReader<
                    '_,
                    '_,
                    '_,
                    Schema,
                    Binding,
                    super::super::Capture,
                >,
            ) -> HandlerResult<Data<Self::Captured>, edit::Denial> {
                super::super::anchors::capture(reader).into()
            }
            fn prepare_captured_decision(
                &self,
                input: &Input,
                captured: Data<Self::Captured>,
                reader: &mut DecisionReader<'_, '_, '_, Schema, Binding>,
            ) -> WorthQueryDecisionPlan<Decision, edit::Denial> {
                let super::super::anchors::Captured = captured.into_data();
                WorthQueryDecisionPlan::immediate(decide(input, reader).into())
            }
        }
        impl OperationHandler<Schema, Binding> for Handler {
            fn decide(
                &self,
                _: &Input,
                _: &mut DecisionReader<'_, '_, '_, Schema, Binding>,
            ) -> Result<Decision, HandlerFailure<edit::Denial>> {
                Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                    std::io::Error::other("an anchored output is decided from its capture"),
                )))
            }
            fn build_candidate(
                &self,
                input: &Input,
                decision: Decision,
                writer: &mut CandidateWriter<'_, Schema, Binding>,
            ) -> Result<edit::Edited, HandlerFailure<edit::Denial>> {
                build(input, decision, writer)
                    .map(|()| edit::Edited)
                    .map_err(|cause| HandlerFailure::Execution(HandlerExecutionDenial::new(cause)))
            }
        }
        pub fn declare(
            schema: ApplicationSchemaDeclarationBuilder<Schema>,
        ) -> ApplicationSchemaDeclarationBuilder<Schema> {
            schema
                .declared_operation::<Operation>(
                    Operation::reference()
                        .definition()
                        .no_external_effect()
                        .no_aftermath()
                        .finish(),
                )
                .application_mutation_binding::<Binding>()
        }
        readiness!($identity);
    };
}

/// The first run creates the output, owned by its model, at one run.
pub mod initial {
    use super::*;
    worth_query_operation!(pub AnchoredInitial for Schema, input InputBinding; access {
        read_entities: [Model, Member];
        read_fields: [ModelFactsRow::COL.modelkey, ModelFactsRow::COL.modelvalue, select_field::<_, _, _, String, _, _>(Storage, Member, MemberFacts, "MemberKey"), select_field::<_, _, _, u64, _, _>(Storage, Member, MemberFacts, "MemberValue")];
        read_relations: [ModelMember];
        writes: [select_field::<_, _, _, String, _, _>(Storage, Member, MemberFacts, "MemberKey"), select_field::<_, _, _, u64, _, _>(Storage, Member, MemberFacts, "MemberValue")];
        creates: [Member]; links: [ModelMember];
    });
    pub type Operation = AnchoredInitial;
    pub struct Outputs;
    pub struct Primary;
    impl WorthQueryApplicationOutputRole for Primary {
        type Schema = Schema;
        type Contract = Outputs;
        type Entity = Member;
        type Action = WorthQueryCreateOutput;
        type Cardinality = WorthQueryExactlyOneOutput;
        const NAME: &'static str = "anchored";
    }
    impl ApplicationMutationOutputContract<Schema> for Outputs {
        const ROLES: &'static [ApplicationMutationOutputRoleDescriptor] =
            &[<Primary as WorthQueryApplicationDeclaredOutputRole>::DESCRIPTOR];
        const ROLE_FAMILIES: &'static [ApplicationMutationOutputRoleFamilyDescriptor] = &[];
    }
    pub struct Decision(WorthQueryInvariantMutationTarget<Schema, Model>);
    anchored_phase!("persistent-naming.anchored.initial", Initial, Primary);

    fn decide(
        input: &Input,
        reader: &mut DecisionReader<'_, '_, '_, Schema, Binding>,
    ) -> Result<Decision, HandlerExecutionDenial> {
        let model = reader.resolve_entity(ModelFactsRow::COL.modelkey, input.key.clone())?;
        Ok(Decision(reader.mutation_target(&model)?))
    }

    fn build(
        input: &Input,
        decision: Decision,
        writer: &mut CandidateWriter<'_, Schema, Binding>,
    ) -> Result<(), WorthQueryApplicationAttemptDenial> {
        let model = writer.projected_entity(&decision.0)?;
        let key = super::super::output_key(&input.key);
        let output = writer.create_entity_in_context(
            &model,
            Member::reference(),
            WorthQueryApplicationEntityKey::new(key.clone()).unwrap(),
        )?;
        writer.initialize_field(&output, member_key(), key.clone())?;
        writer.initialize_field(&output, value(), 1)?;
        writer.link(
            ModelMember::reference(),
            format!("owns:{key}"),
            &model,
            &output,
        )?;
        writer.name_created_entity(&output, outputs::birth(&key, "authored"))?;
        writer.create_output::<Primary>(&output)
    }
}

/// Every later run adds one to the output's value.
pub mod preserve {
    use super::*;
    worth_query_operation!(pub AnchoredPreserve for Schema, input InputBinding; access {
        read_entities: [Model, Member];
        read_fields: [ModelFactsRow::COL.modelkey, ModelFactsRow::COL.modelvalue, select_field::<_, _, _, String, _, _>(Storage, Member, MemberFacts, "MemberKey"), select_field::<_, _, _, u64, _, _>(Storage, Member, MemberFacts, "MemberValue")];
        read_relations: [ModelMember];
        writes: [select_field::<_, _, _, u64, _, _>(Storage, Member, MemberFacts, "MemberValue")];
    });
    pub type Operation = AnchoredPreserve;
    pub struct Outputs;
    pub struct Primary;
    impl WorthQueryApplicationOutputRole for Primary {
        type Schema = Schema;
        type Contract = Outputs;
        type Entity = Member;
        type Action = WorthQueryPreserveOutput;
        type Cardinality = WorthQueryExactlyOneOutput;
        const NAME: &'static str = "anchored";
    }
    impl ApplicationMutationOutputContract<Schema> for Outputs {
        const ROLES: &'static [ApplicationMutationOutputRoleDescriptor] =
            &[<Primary as WorthQueryApplicationDeclaredOutputRole>::DESCRIPTOR];
        const ROLE_FAMILIES: &'static [ApplicationMutationOutputRoleFamilyDescriptor] = &[];
    }
    pub struct Decision {
        output: WorthQueryInvariantMutationTarget<Schema, Member>,
        runs: u64,
    }
    anchored_phase!("persistent-naming.anchored.preserve", Preserve, Primary);

    fn decide(
        _: &Input,
        reader: &mut DecisionReader<'_, '_, '_, Schema, Binding>,
    ) -> Result<Decision, HandlerExecutionDenial> {
        let output = reader.prior_output_preserved_or_created::<
            Binding,
            Primary,
            super::initial::Binding,
            super::initial::Primary,
        >()?;
        let runs = reader.field(&output, value())?.unwrap_or_default();
        Ok(Decision {
            output: reader.mutation_target(&output)?,
            runs,
        })
    }

    fn build(
        _: &Input,
        decision: Decision,
        writer: &mut CandidateWriter<'_, Schema, Binding>,
    ) -> Result<(), WorthQueryApplicationAttemptDenial> {
        let output = writer.projected_entity(&decision.output)?;
        writer.write_field(&output, value(), decision.runs + 1)?;
        writer.preserve_output::<Primary>(&output)
    }
}

pub fn declare(
    schema: ApplicationSchemaDeclarationBuilder<Schema>,
) -> ApplicationSchemaDeclarationBuilder<Schema> {
    preserve::declare(initial::declare(schema))
        .operation_projection_work_budget(preserve::Operation::reference(), PRESERVE_WORK)
}

impl worth_query_decl::facade::application_schema::OperationWrites<initial::Operation>
    for MemberKey
{
}
impl worth_query_decl::facade::application_schema::OperationWrites<initial::Operation>
    for MemberValue
{
}
impl worth_query_decl::facade::application_schema::OperationWrites<preserve::Operation>
    for MemberValue
{
}
