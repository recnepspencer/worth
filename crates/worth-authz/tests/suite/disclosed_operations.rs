//! Filters, keyset pages and aggregates over disclosed rows: exact paging
//! under ties, refusals, and fields the audience cannot observe.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use worth_authz::{
    Ability, Aggregate, AggregateValue, Audience, Authorizer, Comparison, DisclosedRow, Disclosure,
    Error, FieldPolicy, GrantTarget, PageCursor, RebacPolicy, RowFilter, RowOrder, RowRef,
    RowShape, SortDirection,
};
use worth_id::ScopeKey;
use worth_value::Value;

use super::disclosure_projection::sealed;
use super::world::{at, principal, row, FactWorld, MAIN};

/// Rows `(group, amount, note)` with the note sensitive, as principal 1
/// (read only) sees them.
fn disclosed(values: &[(i64, i64)]) -> Vec<DisclosedRow> {
    let mut world = FactWorld::new();
    world.allow(
        principal(1),
        &[Ability::Read],
        GrantTarget::Scope(ScopeKey::__from_raw_storage(1)),
    );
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

/// A filter whose `predicate` reads `reads`, and how often it has run.
fn counted(
    reads: &[usize],
    predicate: impl Fn(&[&Value]) -> bool + Send + Sync + 'static,
) -> (RowFilter, Arc<AtomicUsize>) {
    let calls = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&calls);
    let filter = RowFilter::new(reads.iter().copied(), move |values| {
        counter.fetch_add(1, Ordering::Relaxed);
        Ok(predicate(values))
    });
    (filter, calls)
}

/// A filter reading `field` that matches an integer above `bound`.
fn above(field: usize, bound: i64) -> (RowFilter, Arc<AtomicUsize>) {
    counted(
        &[field],
        move |values| matches!(values, [Value::Int(value)] if *value > bound),
    )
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
        let Some(next) = page.next() else { break };
        // Every cursor crosses the wire as bytes and comes back the same.
        let bytes = next.to_bytes().expect("encodes");
        let back = PageCursor::from_bytes(&order, &bytes).expect("decodes");
        assert_eq!(&back, next);
        cursor = Some(back);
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

/// Rows alike in every field, the one of each slot in `scopes`' scope for
/// it, as an audience reading scopes 1 to 3 alike sees them.
fn tied_in(scopes: [u64; 6]) -> Vec<DisclosedRow> {
    let mut world = FactWorld::new();
    world.allow_scopes(principal(1), &[Ability::Read], &[1, 2, 3]);
    let policy = RebacPolicy::new();
    let access = Authorizer::new(&world, &policy)
        .access(Audience::new(principal(1), MAIN, at(0)))
        .expect("access");
    let disclosure = Disclosure::at_head(access);
    let shape = RowShape::new([FieldPolicy::Open, FieldPolicy::Sensitive]);
    (scopes.iter().zip(0..))
        .map(|(&scope, slot)| {
            let at = RowRef::new(row(1, slot).entity(), ScopeKey::__from_raw_storage(scope));
            disclosure
                .project(at, &shape, &[Value::Int(5), Value::Int(5)])
                .expect("projects")
                .expect("visible")
        })
        .collect()
}

#[test]
fn a_tied_row_keeps_its_place_and_cursor_in_every_scope() {
    let orders = [
        RowOrder::new(),
        RowOrder::new().then_by(0, SortDirection::Descending),
        RowOrder::new().then_by(1, SortDirection::Ascending),
    ];
    for order in orders {
        let listing = |scopes| {
            let rows = tied_in(scopes);
            let first = order.page(rows.clone(), 2, None).expect("pages");
            let after = first.next().expect("more rows follow");
            let rest = order.page(rows, 9, Some(after)).expect("pages");
            let slots: Vec<u64> = (first.rows().iter().chain(rest.rows()))
                .map(|shown| shown.row().entity().slot())
                .collect();
            (slots, after.to_bytes().expect("encodes"))
        };
        let (slots, cursor) = listing([1; 6]);
        assert_eq!(slots, [0, 1, 2, 3, 4, 5]);
        for scopes in [[3, 1, 2, 1, 3, 2], [3, 3, 2, 2, 1, 1], [1, 2, 3, 1, 2, 3]] {
            assert_eq!(listing(scopes), (slots.clone(), cursor.clone()));
        }
    }
}

#[test]
fn withheld_fields_never_match_filters_and_sort_last() {
    let rows = disclosed(&[(1, 50), (2, 5)]);
    let (on_open, _) = above(1, 10);
    assert_eq!(on_open.retain(rows.clone()).expect("filters").len(), 1);
    let (on_withheld, calls) = above(2, i64::MIN);
    assert_eq!(on_withheld.retain(rows.clone()).expect("filters"), vec![]);
    assert_eq!(
        calls.load(Ordering::Relaxed),
        0,
        "a withheld note is never read"
    );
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
fn sealed_or_revealable_secrets_never_reach_a_filter_predicate() {
    let shape = RowShape::new([FieldPolicy::Open, FieldPolicy::Secret]);
    let values = [Value::Int(50), Value::secret(sealed(50))];
    for abilities in [&[Ability::Read][..], &[Ability::Read, Ability::Reveal]] {
        let mut world = FactWorld::new();
        world.allow(
            principal(1),
            abilities,
            GrantTarget::Scope(ScopeKey::__from_raw_storage(1)),
        );
        let policy = RebacPolicy::new();
        let access = Authorizer::new(&world, &policy)
            .access(Audience::new(principal(1), MAIN, at(0)))
            .expect("access");
        let seen = Disclosure::at_head(access)
            .project(row(1, 0), &shape, &values)
            .expect("projects")
            .expect("visible");
        let (on_open, open_calls) = above(0, 10);
        assert_eq!(on_open.matches(&seen), Ok(true), "{abilities:?}");
        assert_eq!(open_calls.load(Ordering::Relaxed), 1);
        for reads in [&[1][..], &[0, 1]] {
            let (on_secret, calls) = counted(reads, |_| true);
            assert_eq!(
                on_secret.matches(&seen),
                Ok(false),
                "{abilities:?} {reads:?}"
            );
            assert_eq!(calls.load(Ordering::Relaxed), 0, "{abilities:?} {reads:?}");
        }
    }
}

#[test]
fn a_predicate_sees_only_its_read_fields_in_order_and_its_refusal_surfaces() {
    let rows = disclosed(&[(3, 50)]);
    let ordered = RowFilter::new([1, 0], |values| {
        Ok(matches!(values, [Value::Int(50), Value::Int(3)]))
    });
    assert_eq!(ordered.reads(), [1, 0]);
    assert_eq!(ordered.matches(&rows[0]), Ok(true));
    let refusing = RowFilter::new([0], |_| Err(Error::FilterNotBoolean));
    assert_eq!(refusing.retain(rows).err(), Some(Error::FilterNotBoolean));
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

#[test]
fn a_cursor_decodes_only_for_its_own_width_and_whole() {
    let rows = disclosed(&[(1, 5), (2, 6), (3, 7)]);
    let order = RowOrder::new().then_by(2, SortDirection::Ascending);
    let first = order.page(rows, 1, None).expect("pages");
    let bytes = first.next().expect("more").to_bytes().expect("encodes");
    let wider = order.clone().then_by(0, SortDirection::Ascending);
    assert_eq!(PageCursor::from_bytes(&wider, &bytes), None);
    assert_eq!(
        PageCursor::from_bytes(&order, &bytes[..bytes.len() - 1]),
        None
    );
    let mut longer = bytes.clone();
    longer.push(0);
    assert_eq!(PageCursor::from_bytes(&order, &longer), None);
}

#[test]
fn a_comparison_admits_only_a_disclosed_value_of_its_kind() {
    let rows = disclosed(&[(1, 50)]);
    let row = rows.first().expect("one row");
    assert!(Comparison::Gt.admits(row.field(1), &Value::Int(10)));
    assert!(!Comparison::Gt.admits(row.field(1), &Value::UInt(10)));
    assert!(
        !Comparison::Gt.admits(row.field(2), &Value::Int(10)),
        "a withheld field cannot be probed"
    );
    assert!(!Comparison::Eq.admits(None, &Value::Int(50)));
}
