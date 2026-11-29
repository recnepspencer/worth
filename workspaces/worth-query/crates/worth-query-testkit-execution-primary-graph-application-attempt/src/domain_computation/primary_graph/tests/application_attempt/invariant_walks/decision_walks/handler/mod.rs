//! A real installed handler uses each complete-read method as a decision input.
use worth_query_declaration::facade::application_schema::fragment::select_field;
use crate::domain_computation::primary_graph::tests::application_attempt::invariant_walks::schema::*;
use crate::domain_computation::primary_graph::tests::application_attempt::invariant_walks::decision_walks::binding::*;
use worth_query_execution::facade::domain_computation::CandidateWriter;
use worth_query_execution::facade::domain_computation::DecisionReader;
use worth_query_execution::facade::domain_computation::HandlerExecutionDenial;
use worth_query_execution::facade::domain_computation::HandlerFailure;
use worth_query_execution::facade::domain_computation::OperationHandler;
use worth_query_declaration::facade::application_schema::RelationDirection::Forward;
pub struct CheckWalkHandler;
impl OperationHandler<WalkSchema, CheckWalkBinding> for CheckWalkHandler {
    fn decide(
        &self,
        input: &CheckWalkInput,
        reader: &mut DecisionReader<'_, '_, '_, WalkSchema, CheckWalkBinding>,
    ) -> Result<CheckWalkDecision, HandlerFailure<CheckWalkOutcome>> {
        let result = (|| {
            let root = reader.scope().clone();
            reader.field(
                &root,
                select_field::<_, _, _, u64, _, _>(WalkSchemaRecords, Node, NodeData, "NodeKey"),
            )?;
            reader.field(
                &root,
                select_field::<_, _, _, bool, _, _>(WalkSchemaRecords, Node, NodeData, "Active"),
            )?;
            let walk = reader
                .bounded_relation_walk(
                    Next::reference(), Forward, &root,
                    worth_query_execution::facade::application_invariants::WorthQueryRelationWalkLimits {
                        maximum_depth: 3, maximum_nodes: 4,
                    },
                )
                .map_err(HandlerExecutionDenial::new)?;
            let last = walk.entities().last().expect("the valid root is visited");
            let duplicate = reader
                .closure(Next::reference(), Forward, &[root.clone(), root.clone()])
                .map_err(HandlerExecutionDenial::new)?;
            assert_eq!(walk.len(), duplicate.len());
            assert!(reader
                .reaches(Next::reference(), &root, &last)
                .map_err(HandlerExecutionDenial::new)?);
            Ok::<_, HandlerExecutionDenial>(CheckWalkDecision {
                root: input.root,
                visited: walk.len() as u64,
            })
        })();
        match result {
            Ok(decision) => Ok(decision),
            Err(stop) => Err(HandlerFailure::Execution(stop)),
        }
    }
    fn build_candidate(
        &self,
        _: &CheckWalkInput,
        decision: CheckWalkDecision,
        candidate: &mut CandidateWriter<'_, WalkSchema, CheckWalkBinding>,
    ) -> Result<CheckWalkOutcome, HandlerFailure<CheckWalkOutcome>> {
        let result = (|| {
            let root = candidate
                .resolve_entity(
                    select_field::<_, _, _, u64, _, _>(
                        WalkSchemaRecords,
                        Node,
                        NodeData,
                        "NodeKey",
                    ),
                    decision.root,
                )
                .map_err(HandlerExecutionDenial::new)?;
            candidate
                .write_field(
                    &root,
                    select_field::<_, _, _, bool, _, _>(
                        WalkSchemaRecords,
                        Node,
                        NodeData,
                        "Active",
                    ),
                    true,
                )
                .map_err(HandlerExecutionDenial::new)?;
            Ok::<_, HandlerExecutionDenial>(CheckWalkOutcome(decision.visited))
        })();
        match result {
            Ok(outcome) => Ok(outcome),
            Err(stop) => Err(HandlerFailure::Execution(stop)),
        }
    }
}
pub fn install(
    schema: &worth_query_installation::facade::WorthQueryInstalledApplicationSchema<WalkSchema>,
    bootstrap: &mut worth_query_execution::facade::domain_computation::WorthQueryPrimaryGraphBootstrap<
        WalkSchema,
    >,
) {
    let installed = schema
        .installed_mutation_binding::<CheckWalkBinding>()
        .unwrap();
    bootstrap
        .install_handler(&installed, CheckWalkHandler)
        .unwrap();
}
