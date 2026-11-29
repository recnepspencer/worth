use super::fixture_values;
use super::fixture_values::{PlanarAdjustmentResult, PlanarMutationDenial, PlanarOperation};
use super::*;
use std::marker::PhantomData;
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::{
    application_operation::*, application_schema::*, worth_query_operation,
    worth_query_operation_creates, worth_query_operation_links, worth_query_operation_reads,
    worth_query_operation_unlinks, worth_query_structured_value_binding,
};

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize)]
pub struct PlanarMutation {
    pub scope_key: String,
    pub operation: PlanarOperation,
}
worth_query_structured_value_binding!(pub PlanarMutationInputBinding for PlanarMutation { identity: "worth.query.certification.planar-mutation-input.v2" });
worth_query_operation!(pub MutatePlanar for Schema: TopologySchemaBinding, input PlanarMutationInputBinding;
    writes [PositionY, Length]
);
worth_query_operation_reads!(MutatePlanar => [Body, PlanarSuccessor]);

worth_query_operation_creates!(MutatePlanar => [Body]);
worth_query_operation_links!(MutatePlanar => [PlanarSuccessor]);
worth_query_operation_unlinks!(MutatePlanar => [PlanarSuccessor]);

pub struct PlanarMutationBinding<Schema>(PhantomData<fn() -> Schema>);

impl<Schema: TopologySchemaBinding> ApplicationMutationBinding<Schema>
    for PlanarMutationBinding<Schema>
{
    const WORKFLOW_POSTURE: worth_query_decl::facade::application_operation::WorkflowPosture<
        Schema,
    > = if Schema::PLANAR_REQUIRES_APPLICATION_PROGRAM {
        worth_query_decl::facade::application_operation::WorkflowPosture::Program
    } else {
        worth_query_decl::facade::application_operation::WorkflowPosture::Direct
    };

    type Input = PlanarMutation;
    type InputBinding = PlanarMutationInputBinding;
    type Result = PlanarAdjustmentResult;
    type ResultBinding = PlanarMutationResultBinding;
    type IdempotencyKey = u64;
    type Operation = MutatePlanar;
    type Decision = ();
    type Denial = PlanarMutationDenial;
    type DenialBinding = PlanarMutationDenialBinding;
    type Output = PlanarOutputs;
    type ScopeBinding = PlanarMutationScope;
    type PrincipalBinding = ConsumerPrincipalBinding;
    type Mapping = ExternalPrincipalMapping;
    type Principal = Principal;
    type PrincipalIdentity = u64;
    type PrincipalIdentityBinding = U64ApplicationValueBinding;
    type SourceExpectation = ApplicationQueryMutationSource<PlanarQuery>;
    const IDENTITY: &'static str = "worth.query.certification.planar-mutation.v1";
    const HANDLER_IDENTITY: &'static str = "worth.query.certification.planar-handler.v4";
    const IDEMPOTENCY_IDENTITY: &'static str = "worth.query.certification.planar-command.v1";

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
impl<Schema: TopologySchemaBinding> ApplicationMutationIntent<Schema> for PlanarMutation {
    type Binding = PlanarMutationBinding<Schema>;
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
mod output_contract;
pub use output_contract::*;
