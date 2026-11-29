//! A field edit reads and writes only the chosen authored value.
use super::authored_identity_model::AuthoredReference;
use super::schema::*;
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
            .operation_read_field(Self::reference(), Key::at("Key"))
            .operation_read_field(Self::reference(), Primary::at("Primary"))
            .operation_read_field(Self::reference(), Calculated::at("Calculated"))
            .operation_read_field(Self::reference(), Ceiling::at("Ceiling"))
            .operation_read_entity(Self::reference(), Number::reference())
            .operation_read_relation(Self::reference(), AuthoredReference::reference())
            .operation_write(Self::reference(), Primary::at("Primary"))
            .operation_write(Self::reference(), Calculated::at("Calculated"))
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
        Key::at("Key")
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
    fn workflow_execution_requirements() -> ApplicationWorkflowExecutionRequirements {
        ApplicationWorkflowExecutionRequirements::not_applicable()
    }
}
impl ApplicationMutationIntent<NumericSchema> for Edit {
    type Binding = EditBinding;
    fn input(&self) -> &Self {
        self
    }
    fn scope_binding(&self) -> Scope {
        Scope::new(Key::at("Key"), self.key.clone())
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
    ) -> HandlerResult<WorthQueryInvariantMutationTarget<NumericSchema, Number>, MissingValue> {
        let root = match reader.resolve_entity(Key::at("Key"), input.key.clone()) {
            Ok(root) => root,
            Err(error) => return HandlerResult::ExecutionDenied(error),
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
                    return HandlerResult::ExecutionDenied(HandlerExecutionDenial::new(cause))
                }
            }
        } else {
            None
        };
        let ceiling_root = match related.as_deref() {
            Some([relation]) => relation.from(),
            None | Some([]) => &root,
            Some(_) => return HandlerResult::DomainDenied(MissingValue),
        };
        let ceiling = match reader.field(ceiling_root, Ceiling::at("Ceiling")) {
            Ok(Some(value)) => value,
            Ok(None) => return HandlerResult::DomainDenied(MissingValue),
            Err(error) => return HandlerResult::ExecutionDenied(error),
        };
        let present = match input.value {
            Value::Primary(value) | Value::AdjacentPrimary(value) if value > ceiling => {
                return HandlerResult::DomainDenied(MissingValue)
            }
            Value::Calculated(_) => reader
                .field(&root, Calculated::at("Calculated"))
                .map(|value| value.is_some()),
            Value::Primary(_) | Value::AdjacentPrimary(_) => reader
                .field(&root, Primary::at("Primary"))
                .map(|value| value.is_some()),
            _ => return HandlerResult::DomainDenied(MissingValue),
        };
        match present {
            Ok(true) => {}
            Ok(false) => return HandlerResult::DomainDenied(MissingValue),
            Err(error) => return HandlerResult::ExecutionDenied(error),
        }
        match reader.mutation_target(&root) {
            Ok(target) => HandlerResult::Completed(target),
            Err(error) => HandlerResult::ExecutionDenied(error),
        }
    }
    fn build_candidate(
        &self,
        input: &Edit,
        target: WorthQueryInvariantMutationTarget<NumericSchema, Number>,
        writer: &mut CandidateWriter<'_, NumericSchema, EditBinding>,
    ) -> HandlerResult<Edited, MissingValue> {
        let target = match writer.projected_entity(&target) {
            Ok(target) => target,
            Err(error) => {
                return HandlerResult::ExecutionDenied(HandlerExecutionDenial::new(error))
            }
        };
        let written = match input.value {
            Value::Calculated(value) => {
                writer.write_field(&target, Calculated::at("Calculated"), value)
            }
            Value::Primary(value) | Value::AdjacentPrimary(value) => {
                writer.write_field(&target, Primary::at("Primary"), Counter(value))
            }
            _ => return HandlerResult::DomainDenied(MissingValue),
        };
        match written {
            Ok(()) => HandlerResult::Completed(Edited),
            Err(error) => HandlerResult::ExecutionDenied(HandlerExecutionDenial::new(error)),
        }
    }
}
