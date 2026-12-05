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
    world::{install_with_probe_factory, Graph, World},
};
use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::schema_types::live_scope;
use worth_relational::facade::identity::{EntityId, RelationId};

#[derive(Clone, Copy)]
enum Read {
    KindAdjacency,
    Undeclared,
    Unprepared,
}

struct LocalRule {
    target: Arc<OnceLock<EntityId>>,
    read: Read,
    key: WorthQueryApplicationInvariantFieldBinding<WalkSchema, Node, u64>,
    inner: WorthQueryApplicationInvariantRelationBinding<WalkSchema, InnerLink, Node, Node>,
    owner: WorthQueryApplicationInvariantRelationBinding<WalkSchema, NodeOwner, Principal, Node>,
    evaluated: Arc<OnceLock<Option<WorthQueryInvariantAccessDenialKind>>>,
    before_and_after: [[Option<u64>; 2]; 2],
}

impl WorthQueryApplicationInvariantRule<WalkSchema> for LocalRule {
    type Scope = Option<(Entity, Entity, Option<Entity>)>;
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
        let hub = touched
            .iter()
            .find(|entity| entity.entity_id() == target)
            .unwrap();
        let cell = touched
            .iter()
            .find(|entity| entity.entity_id() != target)
            .unwrap();
        let mut committed_hub = None;
        if matches!(self.read, Read::KindAdjacency) {
            let committed = planner.committed();
            let touched_before = committed.touched_entities(&self.key)?;
            let before = touched_before
                .iter()
                .find(|entity| entity.entity_id() == target)
                .unwrap();
            self.assert_views((&committed, before), (&proposed, hub))?;
            committed_hub = Some(before.clone());
        } else {
            assert_eq!(proposed.field(&self.key, cell)?, Some(1));
        }
        Ok(Some((cell.clone(), hub.clone(), committed_hub)))
    }

    fn evaluate(
        &self,
        context: &WorthQueryApplicationInvariantContext<'_, '_, WalkSchema>,
        scope: &Self::Scope,
    ) -> Result<WorthQueryApplicationInvariantVerdict<()>, WorthQueryApplicationInvariantError>
    {
        let Some((cell, hub, committed_hub)) = scope else {
            return Ok(WorthQueryApplicationInvariantVerdict::Pass);
        };
        let proposed = context.proposed();
        let result = match self.read {
            Read::KindAdjacency => self.assert_views(
                (&context.committed(), committed_hub.as_ref().unwrap()),
                (&proposed, hub),
            ),
            Read::Undeclared => proposed.relations_to(&self.owner, cell).map(|_| ()),
            Read::Unprepared => proposed.relations_to(&self.inner, hub).map(|_| ()),
        };
        self.evaluated
            .set(result.as_ref().err().map(|error| error.kind()))
            .expect("one evaluation for the append");
        result?;
        Ok(WorthQueryApplicationInvariantVerdict::Pass)
    }
}

impl LocalRule {
    fn assert_views(
        &self,
        committed: (
            &WorthQueryApplicationInvariantReadView<'_, WalkSchema>,
            &Entity,
        ),
        proposed: (
            &WorthQueryApplicationInvariantReadView<'_, WalkSchema>,
            &Entity,
        ),
    ) -> Result<(), WorthQueryInvariantAccessDenial> {
        let before = self.assert_adjacency(committed.0, committed.1, self.before_and_after[0])?;
        let after = self.assert_adjacency(proposed.0, proposed.1, self.before_and_after[1])?;
        for (old, new) in before.into_iter().zip(after) {
            if let (Some(old), Some(new)) = (old, new) {
                assert_eq!(old, new, "retained and retargeted links preserve identity");
            }
        }
        Ok(())
    }

    fn assert_adjacency(
        &self,
        view: &WorthQueryApplicationInvariantReadView<'_, WalkSchema>,
        hub: &Entity,
        [incoming, outgoing]: [Option<u64>; 2],
    ) -> Result<[Option<RelationId>; 2], WorthQueryInvariantAccessDenial> {
        let incoming_rows = view.relations_to(&self.inner, hub)?;
        let outgoing_rows = view.relations_from(&self.inner, hub)?;
        assert_eq!(incoming_rows.len(), usize::from(incoming.is_some()));
        assert_eq!(outgoing_rows.len(), usize::from(outgoing.is_some()));
        for (row, key) in incoming_rows.iter().zip(incoming) {
            assert_eq!(row.to().entity_id(), hub.entity_id());
            assert_eq!(view.field(&self.key, row.from())?, Some(key));
        }
        for (row, key) in outgoing_rows.iter().zip(outgoing) {
            assert_eq!(row.from().entity_id(), hub.entity_id());
            assert_eq!(view.field(&self.key, row.to())?, Some(key));
        }
        Ok([
            incoming_rows.first().map(|row| row.relation_id()),
            outgoing_rows.first().map(|row| row.relation_id()),
        ])
    }
}

fn append_to_hub(
    degree: u64,
    read: Read,
    with_inner_links: bool,
) -> WorthQueryApplicationCommitOutcome {
    let inner_links: &[(u64, u64)] = if with_inner_links {
        &[(0, 2), (2, 0)]
    } else {
        &[]
    };
    let endpoints = [with_inner_links.then_some(0); 2];
    let (world, target, evaluated) = hub_world(degree, read, inner_links, [endpoints; 2]);
    let request = live_scope();
    let (program, hub) = link(&world, &request, 1, 2);
    target.set(hub).unwrap();
    let outcome = commit(&world, &request, program, 226);
    let expected = match read {
        Read::KindAdjacency => None,
        Read::Undeclared => Some(WorthQueryInvariantAccessDenialKind::OutsideDeclaredAccess),
        Read::Unprepared => Some(WorthQueryInvariantAccessDenialKind::OutsidePreparedScope),
    };
    assert_eq!(
        evaluated.get(),
        Some(&expected),
        "the actual hub-incident mutation must invoke the rule and exercise the requested read"
    );
    assert_eq!(
        world.edges().contains(&(1, 2)),
        matches!(read, Read::KindAdjacency)
    );
    outcome
}

type HubTarget = Arc<OnceLock<EntityId>>;
type EvaluationDenial = Arc<OnceLock<Option<WorthQueryInvariantAccessDenialKind>>>;

fn hub_world(
    degree: u64,
    read: Read,
    inner_links: &[(u64, u64)],
    before_and_after: [[Option<u64>; 2]; 2],
) -> (World, HubTarget, EvaluationDenial) {
    let target = Arc::new(OnceLock::new());
    let evaluated = Arc::new(OnceLock::new());
    let graph = Graph {
        nodes: (degree + 3) as usize,
        edges: (3..degree + 3)
            .flat_map(|cell| [(cell, 2), (2, cell)])
            .collect(),
        active: false,
        blocked: vec![],
    };
    let bound_target = target.clone();
    let observation = evaluated.clone();
    let world = install_with_probe_factory(graph, inner_links, move |resolver| {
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
            inner: resolver.typed_relation(InnerLink::reference()).unwrap(),
            owner: resolver.typed_relation(NodeOwner::reference()).unwrap(),
            evaluated: observation,
            before_and_after,
        })
    });
    (world, target, evaluated)
}

mod endpoint_edits;

#[test]
fn typed_kind_adjacency_work_is_independent_of_other_kinds() {
    let _isolation = isolated_request_owner();
    for with_inner_links in [false, true] {
        let units = [10, 50, 500].map(|degree| {
            let outcome = append_to_hub(degree, Read::KindAdjacency, with_inner_links);
            let WorthQueryApplicationCommitOutcome::Committed(receipt) = outcome else {
                panic!("the locally prepared rule must pass: {outcome:?}");
            };
            receipt.mutation_work().unwrap().invariant_work_units()
        });
        eprintln!("Typed invariant work at 10, 50, and 500 Next links with matching edges {with_inner_links}: {units:?}");
        assert_eq!(units, [units[0]; 3], "complete invariant work");
    }
}

#[test]
fn hub_incidence_does_not_grant_undeclared_or_unprepared_reads() {
    let _isolation = isolated_request_owner();
    for read in [Read::Undeclared, Read::Unprepared] {
        let outcome = append_to_hub(10, read, matches!(read, Read::Unprepared));
        assert!(
            matches!(outcome, WorthQueryApplicationCommitOutcome::Denied(_)),
            "{outcome:?}"
        );
    }
}
