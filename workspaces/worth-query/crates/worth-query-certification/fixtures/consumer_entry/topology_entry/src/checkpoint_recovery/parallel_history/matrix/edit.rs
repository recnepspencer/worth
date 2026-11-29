//! One member request prepares and computes, then commits its value once.
use super::application::*;
use crate::principal::*;
use std::marker::PhantomData;
use worth_query_decl::facade::application_schema::fragment::select_field;

use worth_query_decl::facade::{
    application_operation::*, application_schema::*, worth_query_operation,
    worth_query_operation_reads, worth_query_operation_writes,
    worth_query_structured_value_binding,
};
use worth_query_host::facade::primary_graph::*;
#[derive(Clone, Debug, serde::Serialize)]
pub struct Input {
    pub key: u64,
    pub revision: u64,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Outcome {
    pub revision: u64,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Denied {
    pub partition: u64,
}
worth_query_structured_value_binding!(pub InputBinding for Input {identity:"matrix.edit.member.input"});
worth_query_structured_value_binding!(pub ResultBinding for Outcome {identity:"matrix.edit.member.result"});
worth_query_structured_value_binding!(pub DenialBinding for Denied {identity:"matrix.edit.member.denial"});
worth_query_operation!(pub Edit for Schema:SchemaBinding,input InputBinding);
worth_query_operation_reads!(Edit => [Node, NodeKey, Revision]);
worth_query_operation_writes!(Edit => [Revision]);
pub struct Binding<S>(PhantomData<fn() -> S>);
impl<S: SchemaBinding> ApplicationMutationAdmissionBinding<S> for Binding<S> {
    type Admission = ApplicationConventionalAdmission;
}
pub type Scope = ApplicationMutationFieldScope<NodeKey>;
pub struct Decision<S> {
    target: WorthQueryInvariantMutationTarget<S, Node>,
    revision: u64,
}
impl<S: SchemaBinding> ApplicationMutationBinding<S> for Binding<S> {
    type Input = Input;
    type InputBinding = InputBinding;
    type Result = Outcome;
    type ResultBinding = ResultBinding;
    type IdempotencyKey = u64;
    type Operation = Edit;
    type Decision = Decision<S>;
    type Denial = Denied;
    type DenialBinding = DenialBinding;
    type Output = NoApplicationMutationOutputs;
    type ScopeBinding = Scope;
    type PrincipalBinding = ConsumerPrincipalBinding;
    type Mapping = ExternalPrincipalMapping;
    type Principal = Principal;
    type PrincipalIdentity = u64;
    type PrincipalIdentityBinding = U64ApplicationValueBinding;
    type SourceExpectation = ApplicationQueryMutationSource<super::source::Query>;
    const IDENTITY: &'static str = "matrix.edit.apply";
    const HANDLER_IDENTITY: &'static str = "matrix.edit.apply.handler";
    const IDEMPOTENCY_IDENTITY: &'static str = "matrix.edit.apply.command";

    fn scope_field() -> NodeKey {
        select_field::<_, _, _, String, _, _>(HistoryRecords, Node, NodeFacts, "NodeKey")
    }
    fn principal_binding() -> ApplicationPrincipalBindingRef<
        S,
        ConsumerPrincipalBinding,
        ExternalPrincipalMapping,
        Principal,
        u64,
        U64ApplicationValueBinding,
    > {
        ConsumerPrincipalBinding::reference()
    }
}
impl<S: SchemaBinding> ApplicationMutationIntent<S> for Input {
    type Binding = Binding<S>;
    fn input(&self) -> &Self {
        self
    }
    fn scope_binding(&self) -> Scope {
        Scope::new(
            select_field::<_, _, _, String, _, _>(HistoryRecords, Node, NodeFacts, "NodeKey"),
            format!("member-{:03}", self.key),
        )
    }
}

pub struct Handler;
impl OperationHandler<Schema, Binding<Schema>> for Handler {
    fn declared_durable_capabilities() -> Option<
        &'static [worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability],
    > {
        Some(&[worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability::RelationalMutation])
    }
    fn decide(
        &self,
        input: &Input,
        reader: &mut DecisionReader<'_, '_, '_, Schema, Binding<Schema>>,
    ) -> Result<Decision<Schema>, HandlerFailure<Denied>> {
        let node = reader
            .resolve_entity(
                select_field::<_, _, _, String, _, _>(HistoryRecords, Node, NodeFacts, "NodeKey"),
                format!("member-{:03}", input.key),
            )
            .unwrap();
        let _previous = reader
            .field(
                &node,
                select_field::<_, _, _, u64, _, _>(HistoryRecords, Node, NodeFacts, "Revision"),
            )
            .unwrap();
        Ok(Decision {
            target: reader.mutation_target(&node).unwrap(),
            revision: input.revision,
        })
    }

    fn build_candidate(
        &self,
        _: &Input,
        decision: Decision<Schema>,
        writer: &mut CandidateWriter<'_, Schema, Binding<Schema>>,
    ) -> Result<Outcome, HandlerFailure<Denied>> {
        let node = writer.projected_entity(&decision.target).unwrap();
        writer
            .write_field(
                &node,
                select_field::<_, _, _, u64, _, _>(HistoryRecords, Node, NodeFacts, "Revision"),
                decision.revision,
            )
            .unwrap();
        Ok(Outcome {
            revision: decision.revision,
        })
    }
}
pub fn declare<S: SchemaBinding>(
    builder: ApplicationSchemaDeclarationBuilder<S>,
) -> ApplicationSchemaDeclarationBuilder<S> {
    let op = Edit::reference::<S>();
    let ability = crate::checkpoint_recovery::support::scope_authorization::scope_editor(
        Node::reference::<S>(),
    );
    builder
        .operation_requires_ability(op, ability)
        .operation(op.definition().no_external_effect().no_aftermath().finish())
        .operation_projection_work_budget(op, 4096)
        .operation_read_entity(op, Node::reference())
        .operation_read_field(
            op,
            select_field::<_, _, _, String, _, _>(HistoryRecords, Node, NodeFacts, "NodeKey"),
        )
        .operation_read_field(
            op,
            select_field::<_, _, _, u64, _, _>(HistoryRecords, Node, NodeFacts, "Revision"),
        )
        .operation_write(
            op,
            select_field::<_, _, _, u64, _, _>(HistoryRecords, Node, NodeFacts, "Revision"),
        )
        .application_mutation_binding::<Binding<S>>()
}
