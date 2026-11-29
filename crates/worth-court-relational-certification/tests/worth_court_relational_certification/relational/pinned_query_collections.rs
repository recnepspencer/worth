use super::{
    pinned_read_publication::snapshot_for_main,
    proposal_records::{create_entity_with_fields, create_relation, update_name},
};
use std::num::NonZeroUsize;
use worth_execution::{CancellationSource, ExecutionRequest, SerialRequest};
use worth_foundational::{
    expression_api::{
        expressions, ExpressionFunctionCatalog, ExpressionProfile, ExpressionSchema, ExpressionType,
    },
    facade::{
        AspectFieldLocator, AspectValue, CanonicalFieldPath, DeterminismContract, ExecutionBudget,
        ExecutionPosture, ExecutionRequestPolicy, LocatorAuthority, ScalarAspectType,
    },
};
use worth_relational::facade::{
    identity::{EntityId, KindId},
    runtime::*,
    transactions::{AspectFieldPatch, RelationalExecutionDenialCause as Cause},
};
use worth_testkit_relational::{
    aspect_storage::{aspect_key, entity_i64_field_aspect, field_key, AspectSchemaFixture},
    durable_publication::{field_patch, memory_runtime},
    shared_relational_certification_test_execution_policy::serial_request,
};
mod bounded_absence;
mod managed_text;
const ENTITY: KindId = KindId(1);
const LINK: KindId = KindId(2);

fn field(name: &str, family: ScalarAspectType) -> QueryField {
    QueryField {
        locator: AspectFieldLocator::new(
            LocatorAuthority::Authoritative,
            aspect_key(name),
            CanonicalFieldPath::single(field_key(name)),
        ),
        family,
        optional: false,
    }
}

fn scope(candidates: &[EntityId]) -> QueryCollectionScope<'_> {
    QueryCollectionScope {
        candidates,
        kind: ENTITY,
        predicate: QueryRowPredicate::default(),
        related: &[],
        relation_fields: &[],
    }
}

fn selected(result: &RelationalQueryPlanResult) -> Vec<EntityId> {
    result.rows().map(|row| row.entity).collect()
}

#[test]
fn semi_and_anti_join_retain_exact_revisions_for_rejected_rows() {
    let host = serial_request();
    let exec = &ExecutionRequest::serial(&host);
    let runtime = memory_runtime();
    let create =
        |name| create_entity_with_fields(exec, &runtime, name, field_patch("name", "name", name));
    let [a, b, vacant, open, closed] = ["a", "b", "vacant", "open", "closed"].map(create);
    create_relation(exec, &runtime, a, open, "a-open");
    create_relation(exec, &runtime, b, closed, "b-closed");
    create_relation(exec, &runtime, a, closed, "a-closed");
    let candidates = [a, b, vacant];
    let expected = AspectValue::String("open".into());
    let name = field("name", ScalarAspectType::String).locator;
    let profile = ExpressionProfile::interactive();
    let schema = ExpressionSchema::builder()
        .operand("name", ExpressionType::String)
        .unwrap()
        .operand("expected", ExpressionType::String)
        .unwrap()
        .build();
    let catalog = ExpressionFunctionCatalog::builder(&schema, profile).build();
    let expression = expressions()
        .parse("name == expected")
        .unwrap()
        .admit_as(&schema, &catalog, profile, &ExpressionType::Bool)
        .unwrap()
        .compile();
    let query = |pin: &RelationalPinnedRead, polarity, with_expression| {
        let terms = [QueryRelatedPredicate {
            max_related: None,
            relation_kind: LINK,
            direction: RelationalAdjacencyDirection::Outgoing,
            polarity,
            target_kind: ENTITY,
            target: if with_expression {
                QueryRowPredicate {
                    where_filter: Some(QueryWhereFilter {
                        program: &expression,
                        schema: &schema,
                        profile,
                        fields: vec![("name", field("name", ScalarAspectType::String))],
                        constants: vec![("expected", &expected, false)],
                    }),
                    ..Default::default()
                }
            } else {
                QueryRowPredicate {
                    equalities: vec![QueryFieldEquals {
                        field: field("name", ScalarAspectType::String),
                        expected: Some(&expected),
                    }],
                    ..Default::default()
                }
            },
        }];
        pin.execute_query_plan(
            RelationalQueryPlan {
                scope: QueryCollectionScope {
                    related: &terms,
                    ..scope(&candidates)
                },
                ordering: None,
                window: None,
                admit_work: None,
            },
            exec,
        )
        .unwrap()
    };
    let pin = || {
        runtime
            .read_truth()
            .pin_read_capability(&snapshot_for_main(&runtime), &[], exec)
            .unwrap()
    };
    let before = pin();
    let semi = query(&before, QueryRelatedPolarity::Exists, false);
    let anti = query(&before, QueryRelatedPolarity::NotExists, true);
    assert_eq!(selected(&semi), [a]);
    assert_eq!(selected(&anti), [b, vacant]);
    for result in [&semi, &anti] {
        let revisions = result
            .witness
            .adjacencies()
            .map(|fact| (fact.anchor, fact.revision))
            .collect::<Vec<_>>();
        let view = before.project_read();
        let independently_observed = candidates.map(|anchor| {
            (
                anchor,
                view.bounded_adjacency_structural_revision(
                    exec,
                    anchor,
                    LINK,
                    RelationalAdjacencyDirection::Outgoing,
                    1,
                )
                .unwrap()
                .revision(),
            )
        });
        assert_eq!(revisions, independently_observed);
        assert!(revisions[0].1.is_some() && revisions[1].1.is_some());
        assert_eq!(revisions[2].1, None);
        for target in [open, closed] {
            let revision = view
                .entity_field_revision(exec, target, &name)
                .unwrap()
                .unwrap();
            assert!(result.witness.fields().any(|(id, _, locus, observed)| {
                id == target && locus == &name && observed == Some(revision)
            }));
        }
        assert_eq!(result.field_reads, 2, "shared targets are evaluated once");
    }
    update_name(exec, &runtime, closed, "open");
    create_relation(exec, &runtime, vacant, open, "vacant-open");
    assert_eq!(
        selected(&query(&pin(), QueryRelatedPolarity::Exists, true)),
        candidates
    );
    assert_eq!(
        selected(&query(&before, QueryRelatedPolarity::Exists, false)),
        [a]
    );
}

#[test]
fn mixed_direction_keyset_walk_uses_identity_for_equal_keys() {
    let host = serial_request();
    let exec = &ExecutionRequest::serial(&host);
    let mut schema = AspectSchemaFixture::with_default_declared_aspects(
        worth_relational::facade::config::CascadeDeletePolicy::CascadeDeleteRelations,
    );
    schema.entity_aspects.push(entity_i64_field_aspect(
        aspect_key("score"),
        field_key("score"),
    ));
    let runtime = schema.build_runtime();
    let create = |key, name, score| {
        let name = field_patch("name", "name", name);
        let rank = AspectFieldPatch::from_locator(
            worth_relational::facade::transactions::planned_single_field_locator(
                aspect_key("score"),
                field_key("score"),
            ),
            AspectValue::Int64(score),
        );
        let fields = name
            .iter()
            .chain(rank.iter())
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        create_entity_with_fields(exec, &runtime, key, AspectFieldPatch::new(fields))
    };
    let a = create("a", "x", 9);
    let b = create("b", "x", 9);
    let c = create("c", "x", 2);
    let d = create("d", "y", 30);
    let fields = [
        QueryOrderField {
            field: field("name", ScalarAspectType::String),
            direction: QueryOrderDirection::Ascending,
        },
        QueryOrderField {
            field: field("score", ScalarAspectType::Int64),
            direction: QueryOrderDirection::Descending,
        },
    ];
    let pin = runtime
        .read_truth()
        .pin_read_capability(&snapshot_for_main(&runtime), &[], exec)
        .unwrap();
    let candidates = [d, b, c, a];
    let page = |after, width| {
        pin.execute_query_plan(
            RelationalQueryPlan {
                scope: scope(&candidates),
                ordering: Some(QueryCollectionOrdering { fields: &fields }),
                window: Some(QueryPageWindow {
                    after,
                    page_width: width,
                }),
                admit_work: None,
            },
            exec,
        )
        .unwrap()
    };
    let first = page(None, 1);
    assert_eq!(selected(&first), [a.min(b)]);
    assert!(first.has_more());
    let second = page(
        Some(QueryPageAfter::Cursor(first.next_cursor().unwrap())),
        1,
    );
    assert_eq!(selected(&second), [a.max(b)]);
    assert!(second.has_more());
    assert_eq!(second.witness.entities().count(), candidates.len());
    let projection = pin.project_read();
    for entity in candidates {
        for term in &fields {
            let locus = &term.field.locator;
            let revision = projection
                .entity_field_revision(exec, entity, locus)
                .unwrap();
            assert!(revision.is_some());
            assert!(second
                .witness
                .fields()
                .any(|observed| { observed == (entity, ENTITY, locus, revision) }));
        }
    }
    let last = page(
        Some(QueryPageAfter::Cursor(second.next_cursor().unwrap())),
        2,
    );
    assert_eq!(selected(&last), [c, d]);
    assert!(!last.has_more());
    assert!(last.next_cursor().is_none());
    let after_last = page(Some(QueryPageAfter::Cursor(last.rows().last().unwrap())), 2);
    assert!(selected(&after_last).is_empty());
    assert!(!after_last.has_more());
    assert_eq!(
        selected(&page(Some(QueryPageAfter::Entity(a.max(b))), 2)),
        [c, d]
    );
}

#[test]
fn long_expression_runs_in_slices_and_reports_native_request_stops() {
    let host = serial_request();
    let exec = &ExecutionRequest::serial(&host);
    let runtime = memory_runtime();
    let prefix = "x".repeat(32_768);
    let input = format!("{prefix}a");
    let entity =
        create_entity_with_fields(exec, &runtime, "row", field_patch("name", "name", &input));
    let expected = AspectValue::String(format!("{prefix}b").into());
    let schema = ExpressionSchema::builder()
        .operand("name", ExpressionType::String)
        .unwrap()
        .operand("expected", ExpressionType::String)
        .unwrap()
        .build();
    let profile = ExpressionProfile::interactive();
    let catalog = ExpressionFunctionCatalog::builder(&schema, profile).build();
    let program = expressions()
        .parse("name == expected")
        .unwrap()
        .admit_as(&schema, &catalog, profile, &ExpressionType::Bool)
        .unwrap()
        .compile();
    let pin = runtime
        .read_truth()
        .pin_read_capability(&snapshot_for_main(&runtime), &[], exec)
        .unwrap();
    let candidates = [entity];
    let run = |exec: &ExecutionRequest<'_, '_>, admit_work| {
        pin.execute_query_plan(
            RelationalQueryPlan {
                scope: QueryCollectionScope {
                    predicate: QueryRowPredicate {
                        where_filter: Some(QueryWhereFilter {
                            program: &program,
                            schema: &schema,
                            profile,
                            fields: vec![("name", field("name", ScalarAspectType::String))],
                            constants: vec![("expected", &expected, false)],
                        }),
                        ..Default::default()
                    },
                    ..scope(&candidates)
                },
                ordering: None,
                window: None,
                admit_work,
            },
            exec,
        )
    };
    let observed_work = std::cell::Cell::new(0u64);
    let mut observe = |units| {
        observed_work.set(observed_work.get() + units);
        Ok(())
    };
    let result = run(exec, Some(&mut observe)).unwrap();
    assert!(selected(&result).is_empty());
    let view = pin.project_read();
    let locator = field("name", ScalarAspectType::String).locator;
    let exact = view.entity_field_revision(exec, entity, &locator).unwrap();
    assert!(exact.is_some());
    assert_eq!(
        result.witness.fields().collect::<Vec<_>>(),
        [(entity, ENTITY, &locator, exact)]
    );

    let cancellation = CancellationSource::new();
    let controlled = host.clone().with_cancellation(cancellation.token());
    let boundaries = std::cell::Cell::new(0);
    let mut interrupt = |units| {
        if units == 0 {
            boundaries.set(boundaries.get() + 1);
            if boundaries.get() == 3 {
                cancellation.cancel();
            }
        }
        Ok(())
    };
    assert!(matches!(
        run(&ExecutionRequest::serial(&controlled), Some(&mut interrupt)),
        Err(QueryPlanDenial::Execution(Cause::Cancelled))
    ));
    assert_eq!(
        boundaries.get(),
        3,
        "cancel after the first incomplete semantic slice"
    );

    let limited = |memory, work| {
        SerialRequest::from_policy(
            &ExecutionRequestPolicy::new(
                ExecutionPosture::Serial,
                DeterminismContract::CanonicalBitwise,
                ExecutionBudget::new(NonZeroUsize::MIN, Some(memory), Some(work)),
            ),
            CancellationSource::new().token(),
            None,
        )
    };
    let work = limited(4 * 1024 * 1024, observed_work.get() - 1);
    assert!(matches!(
        run(&ExecutionRequest::serial(&work), None),
        Err(QueryPlanDenial::Execution(Cause::WorkExhausted))
    ));
    let memory = limited(8 * 1024, 1_000_000);
    assert!(matches!(
        run(&ExecutionRequest::serial(&memory), None),
        Err(QueryPlanDenial::Execution(
            Cause::PolicyMemoryExhausted { .. } | Cause::DeclaredMemoryExhausted { .. }
        ))
    ));
}
