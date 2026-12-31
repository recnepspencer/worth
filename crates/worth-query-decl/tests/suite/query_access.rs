//! One plan per query: which bound routes it, and which index lists its
//! rows, over parameters and constant filter conjuncts alike.

use std::ops::Bound::{Excluded, Included};

use worth_query_decl::lowering::{Comparison, SortDirection, Value, WorthEntity};
use worth_query_decl::{
    lowering::IndexDecl, lowering::IndexKind, lowering::IndexListing, lowering::OrderDecl,
    lowering::ParamDecl, lowering::ProgramParts, lowering::QueryAccess, lowering::QueryBound,
    lowering::QueryDecl, lowering::QueryParam, lowering::QuerySource, BoundedString, ProgramDecl,
    WorthEntity, WorthScalar,
};

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, WorthScalar)]
#[worth(name = "access.row_name", max = 16)]
struct AccessName(BoundedString<16>);

#[derive(WorthEntity)]
#[worth(name = "access.row")]
struct Row {
    status: i64,
    name: AccessName,
    rank: i64,
    note: Option<i64>,
    #[worth(sensitive)]
    cost: i64,
}

const QUERY: QueryDecl = QueryDecl::new("access.query", "access.row").public();
const OPEN: QueryDecl = QUERY.filter("status == 1");
const NAMED: ParamDecl = ParamDecl::new("name", Row::NAME, Comparison::StartsWith);

const fn ordered(name: &'static str, fields: &'static [u16]) -> IndexDecl {
    IndexDecl::new(name, "access.row", IndexKind::Ordered { fields })
}

fn access(
    queries: &'static [QueryDecl],
    indexes: &'static [IndexDecl],
    params: &[QueryParam],
) -> QueryAccess {
    let parts = ProgramParts::new()
        .entities(&[Row::ENTITY])
        .queries(queries)
        .indexes(indexes);
    let program = ProgramDecl::assemble("access.core", 1, &parts).unwrap();
    program.query_access("access.query").unwrap().bind(params)
}

fn listing(access: &QueryAccess) -> &IndexListing {
    match access.source() {
        QuerySource::Ordered { listing, .. } => listing,
        other => panic!("expected an ordered index, got {other:?}"),
    }
}

fn text(value: &str) -> QueryParam {
    QueryParam::Scalar(Some(Value::text(value)))
}

fn only(value: i64) -> (std::ops::Bound<Value>, std::ops::Bound<Value>) {
    (Included(Value::Int(value)), Included(Value::Int(value)))
}

#[test]
fn a_constant_and_a_parameter_bound_consecutive_keys_of_one_index() {
    const QUERIES: &[QueryDecl] = &[OPEN.require_index().params(&[NAMED]).order(&[
        OrderDecl::new(Row::STATUS, SortDirection::Descending),
        OrderDecl::new(Row::NAME, SortDirection::Ascending),
        OrderDecl::new(Row::RANK, SortDirection::Ascending),
    ])];
    const INDEXES: &[IndexDecl] = &[
        ordered("access.by_name", &[1]),
        ordered("access.by_all", &[0, 1, 2]),
    ];
    let access = access(QUERIES, INDEXES, &[text("ab")]);
    let listing = listing(&access);
    assert!(access.narrows() && listing.is_whole_key());
    assert_eq!(listing.prefix(), [Value::Int(1)]);
    let names = (Included(Value::text("ab")), Excluded(Value::text("ac")));
    assert_eq!(listing.ranges(), Some(&[names][..]));
    // The fixed status orders nothing, so the rest is the whole order.
    let order = listing.order().unwrap();
    assert!(order.is_exact());
    assert_eq!(order.keys(), [1, 2]);
    assert_eq!(order.direction(), SortDirection::Ascending);
}

#[test]
fn a_constant_conjunct_routes_a_query_that_no_index_answers() {
    let bound = access(&[OPEN], &[], &[]);
    let routed = QueryBound::Keys {
        field: 0,
        ranges: vec![only(1)],
    };
    assert_eq!(bound.route(), Some(&routed));
    assert_eq!(bound.source(), &QuerySource::Scan);

    // A withheld value and a condition that is not a conjunct route nothing.
    const WITHHELD: &[QueryDecl] = &[QUERY.filter("cost == 1")];
    const EITHER: &[QueryDecl] = &[QUERY.filter("status == 1 || rank == 2")];
    for queries in [WITHHELD, EITHER] {
        assert_eq!(access(queries, &[], &[]).route(), None);
    }
}

#[test]
fn an_index_whose_key_a_row_may_lack_lists_by_its_leading_field_only() {
    const BY_NOTE: &[IndexDecl] = &[ordered("access.by_note", &[0, 3])];
    let bound = access(&[OPEN], BY_NOTE, &[]);
    assert!(!listing(&bound).is_whole_key());
    const NOTED: &[QueryDecl] = &[QUERY.filter("status == 1 && note > 4")];
    // A bound on the optional field refuses the rows the index lacks.
    let bound = access(NOTED, BY_NOTE, &[]);
    assert!(listing(&bound).is_whole_key());
}

#[test]
fn alternatives_are_listed_once_each_in_index_order() {
    const QUERIES: &[QueryDecl] = &[QUERY.params(&[ParamDecl::member("status", Row::STATUS)])];
    const INDEXES: &[IndexDecl] = &[ordered("access.by_status", &[0])];
    let values = [3, -1, 3, 2].map(Value::Int).to_vec();
    let bound = access(QUERIES, INDEXES, &[QueryParam::In(values)]);
    let ranges = [only(-1), only(2), only(3)];
    assert_eq!(listing(&bound).ranges(), Some(&ranges[..]));
}

#[test]
fn an_index_may_serve_the_order_without_narrowing_a_call() {
    const QUERIES: &[QueryDecl] = &[QUERY
        .params(&[ParamDecl::new("status", Row::STATUS, Comparison::Eq)])
        .order(&[
            OrderDecl::new(Row::RANK, SortDirection::Descending),
            OrderDecl::new(Row::NAME, SortDirection::Ascending),
        ])];
    const INDEXES: &[IndexDecl] = &[ordered("access.by_rank", &[2])];
    let bound = access(QUERIES, INDEXES, &[QueryParam::Scalar(None)]);
    assert!(!bound.narrows());
    let order = listing(&bound).order().unwrap();
    assert_eq!(order.direction(), SortDirection::Descending);
    assert_eq!(order.keys(), [0]);
    assert!(!order.is_exact());
}
