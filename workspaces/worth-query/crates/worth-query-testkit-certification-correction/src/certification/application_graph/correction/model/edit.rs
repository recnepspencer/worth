//! A field edit reads and writes only the chosen authored value.
use super::authored_identity_model::AuthoredReference;
use super::schema::*;
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_host::facade::{
    declaration::{application_operation::*, application_schema::*},
    primary_graph::*,
    *,
};

#[derive(Clone, Debug, worth_foundational::facade::WorthValue)]
pub enum Value {
    Primary(u64),
    Calculated(u64),
    Secondary(u64),
    ReadEnabled(bool),
    Ceiling(u64),
    AdjacentPrimary(u64),
}
#[derive(Clone, Debug, worth_foundational::facade::WorthValue)]
pub struct Edit {
    pub key: String,
    pub value: Value,
}
#[derive(Clone, Debug)]
pub struct Edited;
#[derive(Clone, Debug)]
pub struct MissingValue;
worth_query_structured_value_binding!(pub InputBinding for Edit { identity: "numeric-correction.edit.input.v1" });
worth_query_structured_value_binding!(pub ResultBinding for Edited { identity: "numeric-correction.edit.result.v1" });
worth_query_structured_value_binding!(pub DenialBinding for MissingValue { identity: "numeric-correction.edit.denial.v1" });
worth_query_operation!(pub EditNumber for NumericSchema, input InputBinding;
    writes [Calculated, Primary]
);
worth_query_operation_reads!(EditNumber => [Number, AuthoredReference]);

impl ApplicationDeclaredOperation<NumericSchema> for EditNumber {
    fn declare_access(
        schema: ApplicationSchemaDeclarationBuilder<NumericSchema>,
    ) -> ApplicationSchemaDeclarationBuilder<NumericSchema> {
        schema
            .operation_projection_work_budget(Self::reference(), 8)
            .operation_read_field(
                Self::reference(),
                select_field::<_, _, _, String, _, _>(NumericModel, Number, NumberFacts, "Key"),
            )
            .operation_read_field(
                Self::reference(),
                select_field::<_, _, _, Counter, _, _>(
                    NumericModel,
                    Number,
                    NumberFacts,
                    "Primary",
                ),
            )
            .operation_read_field(
                Self::reference(),
                select_field::<_, _, _, u64, _, _>(NumericModel, Number, NumberFacts, "Calculated"),
            )
            .operation_read_field(
                Self::reference(),
                select_field::<_, _, _, u64, _, _>(NumericModel, Number, NumberFacts, "Ceiling"),
            )
            .operation_read_entity(Self::reference(), Number::reference())
            .operation_read_relation(Self::reference(), AuthoredReference::reference())
            .operation_write(
                Self::reference(),
                select_field::<_, _, _, Counter, _, _>(
                    NumericModel,
                    Number,
                    NumberFacts,
                    "Primary",
                ),
            )
            .operation_write(
                Self::reference(),
                select_field::<_, _, _, u64, _, _>(NumericModel, Number, NumberFacts, "Calculated"),
            )
    }
}

pub struct EditBinding;
impl ApplicationMutationAdmissionBinding<NumericSchema> for EditBinding {
    type Admission = ApplicationConventionalAdmission;
}
pub type Scope = ApplicationMutationFieldScope<Key>;
impl ApplicationMutationBinding<NumericSchema> for EditBinding {
    fn visit_source_disclosure<Visitor: ApplicationSourceDisclosureVisitor<NumericSchema, Self>>(
        visitor: Visitor,
    ) -> Visitor::Output {
        visitor.declared::<super::causal_inspection::SourceDisclosure>()
    }

    type Input = Edit;
    type InputBinding = InputBinding;
    type Result = Edited;
    type ResultBinding = ResultBinding;
    type IdempotencyKey = String;
    type Operation = EditNumber;
    type Decision = WorthQueryInvariantMutationTarget<NumericSchema, Number>;
    type Denial = MissingValue;
    type DenialBinding = DenialBinding;
    type Output = NoApplicationMutationOutputs;
    type ScopeBinding = Scope;
    type PrincipalBinding = ActorBinding;
    type Mapping = ExternalMapping;
    type Principal = Principal;
    type PrincipalIdentity = u64;
    type PrincipalIdentityBinding = U64ApplicationValueBinding;
    type SourceExpectation = NoApplicationMutationSource;
    const IDENTITY: &'static str = "numeric-correction.edit.binding.v1";
    const HANDLER_IDENTITY: &'static str = "numeric-correction.edit.handler.v1";
    const IDEMPOTENCY_IDENTITY: &'static str = "numeric-correction.edit.command.v1";
    fn scope_field() -> Key {
        select_field::<_, _, _, String, _, _>(NumericModel, Number, NumberFacts, "Key")
    }
    fn principal_binding() -> ApplicationPrincipalBindingRef<
        NumericSchema,
        ActorBinding,
        ExternalMapping,
        Principal,
        u64,
        U64ApplicationValueBinding,
    > {
        ActorBinding::reference()
    }
}
impl ApplicationMutationIntent<NumericSchema> for Edit {
    type Binding = EditBinding;
    fn input(&self) -> &Self {
        self
    }
    fn scope_binding(&self) -> Scope {
        Scope::new(
            select_field::<_, _, _, String, _, _>(NumericModel, Number, NumberFacts, "Key"),
            self.key.clone(),
        )
    }
}
pub struct Handler;
impl OperationHandler<NumericSchema, EditBinding> for Handler {
    fn declared_durable_capabilities() -> Option<
        &'static [worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability],
    > {
        Some(&[worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability::RelationalMutation])
    }
    fn decide(
        &self,
        input: &Edit,
        reader: &mut DecisionReader<'_, '_, '_, NumericSchema, EditBinding>,
    ) -> Result<
        WorthQueryInvariantMutationTarget<NumericSchema, Number>,
        HandlerFailure<MissingValue>,
    > {
        let root = match reader.resolve_entity(
            select_field::<_, _, _, String, _, _>(NumericModel, Number, NumberFacts, "Key"),
            input.key.clone(),
        ) {
            Ok(root) => root,
            Err(error) => return Err(HandlerFailure::Execution(error)),
        };
        // This branch consumes the complete incoming list, including empty.
        // The adjacent model's ceiling remains an independent field fact.
        let related = if matches!(input.value, Value::AdjacentPrimary(_)) {
            match reader
                .reader()
                .decision_relations_to(AuthoredReference::reference(), &root)
            {
                Ok(related) => Some(related),
                Err(cause) => {
                    return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                        cause,
                    )))
                }
            }
        } else {
            None
        };
        let ceiling_root = match related.as_deref() {
            Some([relation]) => relation.from(),
            None | Some([]) => &root,
            Some(_) => return Err(HandlerFailure::Domain(MissingValue)),
        };
        let ceiling = match reader.field(
            ceiling_root,
            select_field::<_, _, _, u64, _, _>(NumericModel, Number, NumberFacts, "Ceiling"),
        ) {
            Ok(Some(value)) => value,
            Ok(None) => return Err(HandlerFailure::Domain(MissingValue)),
            Err(error) => return Err(HandlerFailure::Execution(error)),
        };
        let present = match input.value {
            Value::Primary(value) | Value::AdjacentPrimary(value) if value > ceiling => {
                return Err(HandlerFailure::Domain(MissingValue))
            }
            Value::Calculated(_) => reader
                .field(
                    &root,
                    select_field::<_, _, _, u64, _, _>(
                        NumericModel,
                        Number,
                        NumberFacts,
                        "Calculated",
                    ),
                )
                .map(|value| value.is_some()),
            Value::Primary(_) | Value::AdjacentPrimary(_) => reader
                .field(
                    &root,
                    select_field::<_, _, _, Counter, _, _>(
                        NumericModel,
                        Number,
                        NumberFacts,
                        "Primary",
                    ),
                )
                .map(|value| value.is_some()),
            _ => return Err(HandlerFailure::Domain(MissingValue)),
        };
        match present {
            Ok(true) => {}
            Ok(false) => return Err(HandlerFailure::Domain(MissingValue)),
            Err(error) => return Err(HandlerFailure::Execution(error)),
        }
        match reader.mutation_target(&root) {
            Ok(target) => Ok(target),
            Err(error) => Err(HandlerFailure::Execution(error)),
        }
    }
    fn build_candidate(
        &self,
        input: &Edit,
        target: WorthQueryInvariantMutationTarget<NumericSchema, Number>,
        writer: &mut CandidateWriter<'_, NumericSchema, EditBinding>,
    ) -> Result<Edited, HandlerFailure<MissingValue>> {
        let target = match writer.projected_entity(&target) {
            Ok(target) => target,
            Err(error) => {
                return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                    error,
                )))
            }
        };
        let written = match input.value {
            Value::Calculated(value) => writer.write_field(
                &target,
                select_field::<_, _, _, u64, _, _>(NumericModel, Number, NumberFacts, "Calculated"),
                value,
            ),
            Value::Primary(value) | Value::AdjacentPrimary(value) => writer.write_field(
                &target,
                select_field::<_, _, _, Counter, _, _>(
                    NumericModel,
                    Number,
                    NumberFacts,
                    "Primary",
                ),
                Counter(value),
            ),
            _ => return Err(HandlerFailure::Domain(MissingValue)),
        };
        match written {
            Ok(()) => Ok(Edited),
            Err(error) => Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                error,
            ))),
        }
    }
}
