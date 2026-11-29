use super::*;

#[test]
fn bounded_absence_refuses_before_assuming_unexamined_edges_do_not_match() {
    let host = serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let runtime = memory_runtime();
    let create = |name| {
        create_entity_with_fields(execution, &runtime, name, field_patch("name", "name", name))
    };
    let [anchor, first, second] = ["anchor", "first", "second"].map(create);
    create_relation(execution, &runtime, anchor, first, "first-edge");
    create_relation(execution, &runtime, anchor, second, "second-edge");
    let pin = runtime
        .read_truth()
        .pin_read_capability(&snapshot_for_main(&runtime), &[], execution)
        .unwrap();
    let candidates = [anchor];
    let expected = AspectValue::String("unmatched".into());
    let query = |cap| {
        let related = [QueryRelatedPredicate {
            max_related: std::num::NonZeroU32::new(cap),
            relation_kind: LINK,
            direction: RelationalAdjacencyDirection::Outgoing,
            polarity: QueryRelatedPolarity::NotExists,
            target_kind: ENTITY,
            target: QueryRowPredicate {
                equalities: vec![QueryFieldEquals {
                    field: field("name", ScalarAspectType::String),
                    expected: Some(&expected),
                }],
                ..Default::default()
            },
        }];
        pin.execute_query_plan(
            RelationalQueryPlan {
                scope: QueryCollectionScope { related: &related, ..scope(&candidates) },
                ordering: None,
                window: None,
                admit_work: None,
            },
            execution,
        )
    };
    assert!(matches!(query(1), Err(QueryPlanDenial::RelatedCandidateLimit)));
    assert_eq!(selected(&query(2).unwrap()), candidates);
}
