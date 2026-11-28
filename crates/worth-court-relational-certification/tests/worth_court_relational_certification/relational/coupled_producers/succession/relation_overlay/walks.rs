//! Structural reads against the moved relation on each exact overlay pin.
use super::*;

pub(super) fn assert_walks(
    execution: &ExecutionRequest<'_, '_>,
    pin: &RelationalPinnedRead<RelationalAppliedCandidateReadIdentity>,
    root: EntityId,
    relation: RelationId,
    target: EntityId,
) {
    use worth_foundational::facade::RelationDirection;
    use worth_relational::facade::read::{
        BoundedPinnedStructuralWalk, PinnedStructuralWalkBudget, PinnedStructuralWalkLimit,
    };
    use worth_relational::facade::transactions::RelationalExecutionDenialCause;
    let scope = || {
        PinnedStructuralWalkScope::new(
            std::slice::from_ref(&root),
            KindId(1),
            LINK,
            RelationDirection::Forward,
        )
    };
    let walk = pin.complete_relation_walk(execution, scope()).unwrap();
    assert_eq!(
        walk.visits()
            .iter()
            .map(|row| row.entity.entity_id)
            .collect::<Vec<_>>(),
        [root, target]
    );
    assert_eq!(walk.relations()[0].relation_id, relation);

    let bounded = pin
        .bounded_relation_walk(
            execution,
            scope(),
            PinnedStructuralWalkBudget {
                maximum_depth: 1,
                maximum_nodes: 2,
            },
        )
        .unwrap();
    let BoundedPinnedStructuralWalk::Complete(bounded) = bounded else {
        panic!("one edge and its endpoints fit the exact bound");
    };
    assert_eq!(walk.visits(), bounded.visits());
    assert_eq!(walk.relations(), bounded.relations());

    let budget = PinnedStructuralWalkBudget {
        maximum_depth: 3,
        maximum_nodes: 1,
    };
    assert!(matches!(
        pin.bounded_relation_walk(execution, scope(), budget),
        Ok(BoundedPinnedStructuralWalk::BudgetExhausted {
            limit: PinnedStructuralWalkLimit::Nodes,
            ..
        })
    ));
    let cancellation = worth_execution::CancellationSource::new();
    let host = request().with_cancellation(cancellation.token());
    cancellation.cancel();
    let stopped = ExecutionRequest::serial(&host);
    assert_eq!(
        pin.complete_relation_walk(&stopped, scope())
            .unwrap_err()
            .kind,
        PinnedStructuralWalkDenialKind::Read(RelationalExecutionDenialCause::Cancelled)
    );
    assert!(matches!(
        pin.project_candidate()
            .outgoing_relations_of_kind(&stopped, root, LINK),
        Err(RelationalExecutionDenialCause::Cancelled)
    ));
}
