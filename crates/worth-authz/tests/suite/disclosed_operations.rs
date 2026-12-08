//! Filters, keyset pages and aggregates over disclosed rows: exact paging
//! under ties, refusals, and fields the audience cannot observe.

use worth_authz::{
    Ability, Aggregate, AggregateValue, Audience, Authorizer, DisclosedRow, Disclosure, Error,
    FieldPolicy, GrantTarget, RebacPolicy, RowFilter, RowOrder, RowShape, SortDirection,
};
use worth_expr::{
    ExpressionDraft, ExpressionFunctionCatalog, ExpressionProfile, ExpressionSchema, ExpressionType,
};
use worth_value::Value;

use super::world::{at, principal, row, FactWorld, MAIN};

/// Rows `(group, amount, note)` with the note sensitive, as principal 1
/// (read only) sees them.
fn disclosed(values: &[(i64, i64)]) -> Vec<DisclosedRow> {
    let mut world = FactWorld::new();
    world.allow(principal(1), &[Ability::Read], GrantTarget::Branch(MAIN));
    let policy = RebacPolicy::new();
    let access = Authorizer::new(&world, &policy)
        .access(Audience::new(principal(1), MAIN, at(0)))
        .expect("access");
    let disclosure = Disclosure::at_head(access);
    let shape = RowShape::new([FieldPolicy::Open, FieldPolicy::Open, FieldPolicy::Sensitive]);
    values
        .iter()
        .enumerate()
        .map(|(slot, &(group, amount))| {
            let fields = [Value::Int(group), Value::Int(amount), Value::Int(amount)];
            disclosure
                .project(row(1, slot as u64), &shape, &fields)
                .expect("projects")
                .expect("visible")
        })
        .collect()
}

fn filter(source: &str, operand: &str, field: usize) -> Result<RowFilter, Error> {
    let schema = ExpressionSchema::builder()
        .operand(operand, ExpressionType::INT64)
        .expect("operand")
        .build();
    let profile = ExpressionProfile::interactive();
    let catalog = ExpressionFunctionCatalog::builder(&schema, profile).build();
    let admitted = ExpressionDraft::parse(source)
        .expect("parses")
        .admit(&schema, &catalog, profile)
        .expect("admits");
    RowFilter::new(&admitted, &schema, &[(operand, field)])
}

#[test]
fn keyset_pages_visit_every_row_once_despite_ties() {
    let rows = disclosed(&[(1, 5), (2, 5), (1, 5), (3, 1), (2, 9), (1, 5), (3, 5)]);
    let order = RowOrder::new()
        .then_by(1, SortDirection::Descending)
        .then_by(0, SortDirection::Ascending);
    let mut expected = rows.clone();
    order.sort(&mut expected);
    let mut seen = Vec::new();
    let mut cursor = None;
    loop {
        let page = order.page(rows.clone(), 2, cursor.as_ref()).expect("pages");
        assert!(page.rows().len() <= 2);
        seen.extend(page.rows().iter().cloned());
        match page.next() {
            Some(next) => cursor = Some(next.clone()),
            None => break,
        }
    }
    assert_eq!(seen, expected);
    let foreign = RowOrder::new().then_by(0, SortDirection::Ascending);
    let first = order.page(rows.clone(), 2, None).expect("pages");
    assert_eq!(
        foreign.page(rows.clone(), 2, first.next()).err(),
        Some(Error::CursorOrderMismatch)
    );
    assert_eq!(order.page(rows, 0, None).err(), Some(Error::ZeroLimit));
}

#[test]
fn withheld_fields_never_match_filters_and_sort_last() {
    let rows = disclosed(&[(1, 50), (2, 5)]);
    let on_open = filter("amount > 10", "amount", 1).expect("binds");
    assert_eq!(on_open.retain(rows.clone()).expect("filters").len(), 1);
    let on_withheld = filter("note > 0 || note <= 0", "note", 2).expect("binds");
    assert_eq!(on_withheld.retain(rows.clone()).expect("filters"), vec![]);
    let mut sorted = rows.clone();
    RowOrder::new()
        .then_by(2, SortDirection::Ascending)
        .then_by(1, SortDirection::Ascending)
        .sort(&mut sorted);
    assert_eq!(
        sorted[0].field(1),
        Some(&worth_authz::DisclosedField::Value(Value::Int(5)))
    );
}

#[test]
fn filters_refuse_unbound_operands_and_non_boolean_results() {
    let schema = ExpressionSchema::builder()
        .operand("amount", ExpressionType::INT64)
        .expect("operand")
        .build();
    let profile = ExpressionProfile::interactive();
    let catalog = ExpressionFunctionCatalog::builder(&schema, profile).build();
    let admit = |source: &str| {
        ExpressionDraft::parse(source)
            .expect("parses")
            .admit(&schema, &catalog, profile)
            .expect("admits")
    };
    assert_eq!(
        RowFilter::new(&admit("amount > 1"), &schema, &[]).err(),
        Some(Error::FilterOperandUnbound {
            operand: "amount".into()
        })
    );
    assert_eq!(
        RowFilter::new(&admit("amount + 1"), &schema, &[("amount", 1)]).err(),
        Some(Error::FilterNotBoolean)
    );
}

#[test]
fn aggregates_fold_only_disclosed_values() {
    let rows = disclosed(&[(1, 5), (2, -9), (3, 40)]);
    let over = |aggregate: Aggregate| aggregate.over(&rows).expect("aggregates");
    assert_eq!(over(Aggregate::Count), AggregateValue::Count(3));
    assert_eq!(
        over(Aggregate::CountDisclosed(2)),
        AggregateValue::Count(0),
        "notes are withheld"
    );
    assert_eq!(over(Aggregate::Sum(1)), AggregateValue::Sum(36));
    assert_eq!(over(Aggregate::Sum(2)), AggregateValue::Sum(0));
    assert_eq!(
        over(Aggregate::Min(1)),
        AggregateValue::Extreme(Some(Value::Int(-9)))
    );
    assert_eq!(
        over(Aggregate::Max(0)),
        AggregateValue::Extreme(Some(Value::Int(3)))
    );
    assert_eq!(over(Aggregate::Max(2)), AggregateValue::Extreme(None));
    let huge = disclosed(&[(1, i64::MAX), (1, i64::MAX)]);
    assert_eq!(
        Aggregate::Sum(1).over(&huge),
        Ok(AggregateValue::Sum(2 * i128::from(i64::MAX)))
    );
}
