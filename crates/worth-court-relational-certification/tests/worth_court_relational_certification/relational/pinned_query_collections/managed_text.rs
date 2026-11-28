use super::*;
use std::sync::Arc;
use worth_execution::ExecutionImmutableBytes;
use worth_foundational::facade::{ContractValidatedAspectValueView, InternedString};
use worth_relational::facade::{
    mvcc::RelationalTransactionIntent,
    transactions::{planned_single_field_locator, CreateIntent, MutationIntent},
};
use worth_testkit_relational::{
    aspect_storage::publications::{changed_entities, release_test_commit_snapshot},
    durable_publication::batch_create,
};

fn create_with_managed_text(
    execution: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    name: &str,
) -> EntityId {
    let (_, basis) = runtime
        .observe_branch(&runtime.main_branch_identity())
        .unwrap();
    let bytes = ExecutionImmutableBytes::from_external_bytes(Arc::new(name.as_bytes().into()));
    let text = runtime.admit_field_text(execution, &basis, &bytes).unwrap();
    let value = text.field_value_for(&basis).unwrap();
    assert!(matches!(
        value,
        AspectValue::String(InternedString::Symbol(_))
    ));
    let mut batch = batch_create(&format!("row-{name}"));
    let MutationIntent::Create(CreateIntent::Entity(entity)) = &mut batch.intents[0] else {
        panic!("expected an authored entity");
    };
    entity.fields = AspectFieldPatch::from_locator(
        planned_single_field_locator(aspect_key("name"), field_key("name")),
        value,
    );
    let mut transaction = runtime
        .begin_branch_transaction(&basis, RelationalTransactionIntent::ordinary())
        .unwrap();
    transaction
        .push_batch(batch, execution.allocation_policy())
        .unwrap();
    let commit = transaction.commit(execution, runtime).unwrap();
    let id = changed_entities(&commit)[0];
    let record = runtime
        .read_truth()
        .visible_entity_at_version(execution, id, commit.version_id)
        .unwrap()
        .unwrap();
    let state = record.authoritative_aspect_state.as_ref().unwrap();
    let value = match state.get(&aspect_key("name")).unwrap().view() {
        ContractValidatedAspectValueView::Scalar(value) => value,
        ContractValidatedAspectValueView::Struct(fields) => fields.get(&field_key("name")).unwrap(),
    };
    assert!(matches!(
        value,
        AspectValue::String(InternedString::Symbol(_))
    ));
    release_test_commit_snapshot(runtime, &commit);
    id
}

#[test]
fn collection_predicates_ordering_and_cursors_use_managed_dictionary_text() {
    let host = serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let runtime = memory_runtime();
    let [b, a] = ["b", "a"].map(|name| create_with_managed_text(execution, &runtime, name));
    let candidates = [b, a];
    let pin = runtime
        .read_truth()
        .pin_read_capability(&snapshot_for_main(&runtime), &[], execution)
        .unwrap();
    let dictionary = pin.symbols();
    assert!(dictionary.symbol("b").unwrap() < dictionary.symbol("a").unwrap());
    let name = || field("name", ScalarAspectType::String);
    let expected = AspectValue::String("a".into());
    let select = |predicate| {
        pin.execute_query_plan(
            RelationalQueryPlan {
                scope: QueryCollectionScope {
                    predicate,
                    ..scope(&candidates)
                },
                ordering: None,
                window: None,
                admit_work: None,
            },
            execution,
        )
        .unwrap()
    };
    let equality = select(QueryRowPredicate {
        equalities: vec![QueryFieldEquals {
            field: name(),
            expected: Some(&expected),
        }],
        ..QueryRowPredicate::default()
    });
    assert_eq!(selected(&equality), [a]);

    let schema = ExpressionSchema::builder()
        .operand("name", ExpressionType::String)
        .unwrap()
        .operand("wanted", ExpressionType::String)
        .unwrap()
        .build();
    let profile = ExpressionProfile::interactive();
    let catalog = ExpressionFunctionCatalog::builder(&schema, profile).build();
    let program = expressions()
        .parse("name == wanted")
        .unwrap()
        .admit_as(&schema, &catalog, profile, &ExpressionType::Bool)
        .unwrap()
        .compile();
    let filtered = select(QueryRowPredicate {
        where_filter: Some(QueryWhereFilter {
            program: &program,
            schema: &schema,
            profile,
            fields: vec![("name", name())],
            constants: vec![("wanted", &expected, false)],
        }),
        ..QueryRowPredicate::default()
    });
    assert_eq!(selected(&filtered), [a]);

    for (direction, start, end) in [
        (QueryOrderDirection::Ascending, (a, "a"), b),
        (QueryOrderDirection::Descending, (b, "b"), a),
    ] {
        let fields = [QueryOrderField {
            field: name(),
            direction,
        }];
        let page = |after| {
            pin.execute_query_plan(
                RelationalQueryPlan {
                    scope: scope(&candidates),
                    ordering: Some(QueryCollectionOrdering { fields: &fields }),
                    window: Some(QueryPageWindow {
                        after,
                        page_width: 1,
                    }),
                    admit_work: None,
                },
                execution,
            )
            .unwrap()
        };
        let first = page(None);
        assert_eq!(selected(&first), [start.0]);
        assert!(first.has_more());
        let cursor = first.next_cursor().unwrap();
        assert_eq!(cursor.entity, start.0);
        assert!(matches!(
            cursor.values.as_slice(),
            [AspectValue::String(InternedString::Raw(text))] if text == start.1
        ));
        let last = page(Some(QueryPageAfter::Cursor(cursor)));
        assert_eq!(selected(&last), [end]);
        assert!(!last.has_more());
        assert!(last.next_cursor().is_none());
    }
}
