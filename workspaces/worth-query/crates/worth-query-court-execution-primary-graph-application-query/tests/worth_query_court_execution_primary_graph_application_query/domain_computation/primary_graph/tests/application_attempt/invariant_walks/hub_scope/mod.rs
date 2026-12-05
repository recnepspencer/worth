//! One authored link into a hub, measured across Native and typed callbacks.
use super::commit;
use std::sync::{Arc, OnceLock};
use worth_query_declaration::facade::application_schema::fragment::select_field;
use worth_query_execution::facade::application_invariants::*;
use worth_query_execution::facade::domain_computation::WorthQueryApplicationCommitOutcome;
use worth_query_testkit_execution_primary_graph_application_attempt::domain_computation::primary_graph::tests::{
    application_attempt::invariant_walks::{observation::Entity, schema::*},
    fixture::reconstruction_execution::isolated_request_owner,
};
use worth_query_testkit_execution_primary_graph_application_attempt_2::domain_computation::primary_graph::tests::application_attempt::invariant_walks::{
    program::link::link,
    world::{install_with_probe_factory, Graph},
};
use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::schema_types::live_scope;
use worth_relational::facade::identity::EntityId;

#[derive(Clone, Copy)]
enum Read {
    Cell,
    Undeclared,
    Unprepared,
}

struct LocalRule {
    target: Arc<OnceLock<EntityId>>,
    read: Read,
    key: WorthQueryApplicationInvariantFieldBinding<WalkSchema, Node, u64>,
    next: WorthQueryApplicationInvariantRelationBinding<WalkSchema, Next, Node, Node>,
    owner: WorthQueryApplicationInvariantRelationBinding<WalkSchema, NodeOwner, Principal, Node>,
    evaluated: Arc<OnceLock<Option<WorthQueryInvariantAccessDenialKind>>>,
}

impl WorthQueryApplicationInvariantRule<WalkSchema> for LocalRule {
    type Scope = Option<(Entity, Entity)>;
    type Refusal = ();
    type RefusalBinding = WorthQueryEmptyInvariantRefusal;

    fn prepare_scope(
        &self,
        planner: &mut WorthQueryApplicationInvariantScopePlanner<'_, '_, WalkSchema>,
    ) -> Result<Self::Scope, WorthQueryApplicationInvariantError> {
        let Some(&target) = self.target.get() else {
            return Ok(None);
        };
        let proposed = planner.proposed();
        let touched = proposed.touched_entities(&self.key)?;
        let [first, second] = touched.as_slice() else {
            panic!("the authored link touches exactly its two endpoints");
        };
        let (cell, hub) = if first.entity_id() == target {
            (second, first)
        } else {
            (first, second)
        };
        assert_eq!(hub.entity_id(), target);
        assert_eq!(proposed.field(&self.key, cell)?, Some(1));
        assert_eq!(planner.reads().field_reads(), 1);
        Ok(Some((cell.clone(), hub.clone())))
    }

    fn evaluate(
        &self,
        context: &WorthQueryApplicationInvariantContext<'_, '_, WalkSchema>,
        scope: &Self::Scope,
    ) -> Result<WorthQueryApplicationInvariantVerdict<()>, WorthQueryApplicationInvariantError>
    {
        let Some((cell, hub)) = scope else {
            return Ok(WorthQueryApplicationInvariantVerdict::Pass);
        };
        let proposed = context.proposed();
        assert_eq!(proposed.field(&self.key, cell)?, Some(1));
        let result = match self.read {
            Read::Cell => Ok(()),
            Read::Undeclared => proposed.relations_to(&self.owner, cell).map(|_| ()),
            Read::Unprepared => proposed.relations_to(&self.next, hub).map(|_| ()),
        };
        self.evaluated
            .set(result.as_ref().err().map(|error| error.kind()))
            .expect("one evaluation for the append");
        result?;
        Ok(WorthQueryApplicationInvariantVerdict::Pass)
    }
}

fn append_to_hub(degree: u64, read: Read) -> WorthQueryApplicationCommitOutcome {
    let target = Arc::new(OnceLock::new());
    let evaluated = Arc::new(OnceLock::new());
    let graph = Graph {
        nodes: (degree + 3) as usize,
        edges: (3..degree + 3).map(|cell| (cell, 2)).collect(),
        active: false,
        blocked: vec![],
    };
    let bound_target = target.clone();
    let observation = evaluated.clone();
    let world = install_with_probe_factory(graph, move |resolver| {
        Ok(LocalRule {
            target: bound_target,
            read,
            key: resolver
                .typed_field(select_field::<_, _, _, u64, _, _>(
                    WalkSchemaRecords,
                    Node,
                    NodeData,
                    "NodeKey",
                ))
                .unwrap(),
            next: resolver.typed_relation(Next::reference()).unwrap(),
            owner: resolver.typed_relation(NodeOwner::reference()).unwrap(),
            evaluated: observation,
        })
    });
    let request = live_scope();
    let (program, hub) = link(&world, &request, 1, 2);
    target.set(hub).unwrap();
    let outcome = commit(&world, &request, program, 226);
    let expected = match read {
        Read::Cell => None,
        Read::Undeclared => Some(WorthQueryInvariantAccessDenialKind::OutsideDeclaredAccess),
        Read::Unprepared => Some(WorthQueryInvariantAccessDenialKind::OutsidePreparedScope),
    };
    assert_eq!(
        evaluated.get(),
        Some(&expected),
        "the actual hub-incident mutation must invoke the rule and exercise the requested read"
    );
    assert_eq!(world.edges().contains(&(1, 2)), matches!(read, Read::Cell));
    outcome
}

#[test]
fn typed_cell_rule_work_is_independent_of_untouched_hub_degree() {
    let _isolation = isolated_request_owner();
    let units = [10, 50, 500].map(|degree| {
        let outcome = append_to_hub(degree, Read::Cell);
        let WorthQueryApplicationCommitOutcome::Committed(receipt) = outcome else {
            panic!("the locally prepared cell rule must pass: {outcome:?}");
        };
        // The serial path carries the same rule meter through preparation and
        // evaluation. Mutation work includes the installed Native receipts.
        receipt.mutation_work().unwrap().invariant_work_units()
    });
    eprintln!("Typed invariant work at 10, 50, and 500 links: {units:?}");
    assert_eq!(units, [units[0]; 3], "complete invariant work");
}

#[test]
fn hub_incidence_does_not_grant_undeclared_or_unprepared_reads() {
    let _isolation = isolated_request_owner();
    for read in [Read::Undeclared, Read::Unprepared] {
        let outcome = append_to_hub(10, read);
        assert!(
            matches!(outcome, WorthQueryApplicationCommitOutcome::Denied(_)),
            "{outcome:?}"
        );
    }
}
