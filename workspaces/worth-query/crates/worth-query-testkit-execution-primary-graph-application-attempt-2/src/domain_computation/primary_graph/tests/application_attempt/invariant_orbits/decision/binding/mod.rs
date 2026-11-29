//! A field-writing operation whose decision depends on a persistent orbit.
use worth_query_declaration::facade::application_schema::fragment::select_field;
use crate::domain_computation::primary_graph::tests::application_attempt::invariant_orbits::schema::*;
use worth_query_declaration::facade::application_operation::*;
use worth_query_declaration::facade::application_schema::*;
use worth_query_declaration::*;
#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize)]
pub struct CheckOrbitInput {
    pub root: u64,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CheckOrbitOutcome(pub u64);
pub struct CheckOrbitDecision {
    pub root: u64,
    pub count: u64,
}
worth_query_portable_type!(CheckOrbitInput => "worth.query.test.check-orbit-input.v1");
worth_query_structured_value_binding!(pub CheckOrbitInputBinding for CheckOrbitInput {identity:"worth.query.test.check-orbit-input.v1"});
worth_query_portable_type!(CheckOrbitOutcome => "worth.query.test.check-orbit-outcome.v1");
worth_query_structured_value_binding!(pub CheckOrbitOutcomeBinding for CheckOrbitOutcome {identity:"worth.query.test.check-orbit-outcome.v1"});
worth_query_operation!(pub CheckOrbit for S: OrbitModel,input CheckOrbitInputBinding;
    writes [Marked]
);
worth_query_operation_reads!(CheckOrbit => [Node, Next]);

worth_query_mutation_binding!(pub CheckOrbitBinding for CheckOrbitInput,
    schema generic S: OrbitModel, identity "worth.query.test.check-orbit-mutation.v1",
    input CheckOrbitInputBinding,operation CheckOrbit,result CheckOrbitOutcomeBinding,
    idempotency String,identity "worth.query.test.check-orbit-key.v1",
    decision CheckOrbitDecision,denial CheckOrbitOutcomeBinding,
    handler identity "worth.query.test.check-orbit-handler.v1",
    outputs NoApplicationMutationOutputs,source NoApplicationMutationSource,
    principal binding IdentityBinding::reference(),binding_type IdentityBinding,
    mapping ExternalMapping,principal_entity Principal,principal_identity u64,identity_binding U64ApplicationValueBinding,
    scope NodeKey,
    field select_field::<_, _, _, u64, _, _>(OrbitRecords, Node, NodeData, "NodeKey"),value_field root,
);
pub fn declare<S: OrbitModel>(
    schema: ApplicationSchemaDeclarationBuilder<S>,
) -> ApplicationSchemaDeclarationBuilder<S> {
    crate::domain_computation::primary_graph::tests::application_attempt::invariant_orbits::decision::components::binding::declare(
        schema
            .operation(
                CheckOrbit::reference()
                    .definition()
                    .no_external_effect()
                    .no_aftermath()
                    .finish(),
            )
            .operation_read_entity(CheckOrbit::reference(), Node::reference())
            .operation_read_field(CheckOrbit::reference(), select_field::<OrbitRecords, Node, NodeData, u64, _, _>(OrbitRecords, Node, NodeData, "NodeKey"))
            .operation_read_field(CheckOrbit::reference(), select_field::<OrbitRecords, Node, NodeData, bool, _, _>(OrbitRecords, Node, NodeData, "Marked"))
            .operation_read_relation(CheckOrbit::reference(), Next::reference())
            .operation_expected_fact(CheckOrbit::reference(), select_field::<OrbitRecords, Node, NodeData, bool, _, _>(OrbitRecords, Node, NodeData, "Marked"))
            .operation_write(CheckOrbit::reference(), select_field::<OrbitRecords, Node, NodeData, bool, _, _>(OrbitRecords, Node, NodeData, "Marked"))
            .application_mutation_binding::<CheckOrbitBinding<S>>(),
    )
}
