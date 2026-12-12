//! Required indexes must narrow the candidate set for every call.
use worth_query_decl::{
    BoundedString, CompareOp, Error, IndexDecl, IndexKind, ParamDecl, ProgramDecl, ProgramParts,
    QueryDecl, WorthEntity, WorthQuery, WorthSchema,
};

#[derive(WorthSchema)]
#[worth(entity = "plan.row")]
struct Row {
    #[worth(index(ordered))]
    name: BoundedString<16>,
    sequence: i64,
    #[worth(sensitive)]
    cost: i64,
    priority: Option<i64>,
}

#[derive(WorthQuery)]
#[worth(query(name = "plan.names", from = Row, public, require_index))]
struct Names {
    #[worth(cmp = "starts_with")]
    name: BoundedString<16>,
}

const REQUIRED: QueryDecl = QueryDecl::new("plan.selected", "plan.row")
    .public()
    .require_index();
const SEQUENCE: QueryDecl =
    REQUIRED.params(&[ParamDecl::new("sequence", Row::SEQUENCE, CompareOp::Eq)]);
const EARLIER: QueryDecl =
    REQUIRED.params(&[ParamDecl::new("sequence", Row::SEQUENCE, CompareOp::Lt)]);
const COST: QueryDecl = REQUIRED.params(&[ParamDecl::new("cost", Row::COST, CompareOp::Eq)]);
const OPTIONAL: QueryDecl =
    REQUIRED.params(&[ParamDecl::new("priority", Row::PRIORITY, CompareOp::Eq)]);
const UNEQUAL: QueryDecl =
    REQUIRED.params(&[ParamDecl::new("sequence", Row::SEQUENCE, CompareOp::Ne)]);

const fn ordered(fields: &'static [u16]) -> IndexDecl {
    IndexDecl::new("plan.ordered", "plan.row", IndexKind::Ordered { fields })
}

fn assemble(
    queries: &'static [QueryDecl],
    indexes: &'static [IndexDecl],
) -> Result<ProgramDecl, Error> {
    let parts = ProgramParts::new()
        .entities(&[Row::ENTITY])
        .queries(queries)
        .indexes(indexes);
    ProgramDecl::assemble("plan.core", 1, &parts)
}

#[test]
fn a_required_index_needs_a_bound_on_the_leading_key_and_every_key_open() {
    const BY_SEQUENCE: &[IndexDecl] = &[ordered(&[1])];
    const BY_COST: &[IndexDecl] = &[ordered(&[2])];
    const MIXED: &[IndexDecl] = &[ordered(&[1, 2])];
    const BY_PRIORITY: &[IndexDecl] = &[ordered(&[3])];
    const NONLEADING: &[IndexDecl] = &[ordered(&[0, 1])];
    const CASES: &[(&[QueryDecl], &[IndexDecl])] = &[
        (&[SEQUENCE], &[]),
        (&[OPTIONAL], BY_PRIORITY),
        (&[COST], BY_COST),
        (&[SEQUENCE], MIXED),
        (&[SEQUENCE], NONLEADING),
        (&[UNEQUAL], BY_SEQUENCE),
    ];
    for &(queries, indexes) in CASES {
        assert_eq!(
            assemble(queries, indexes).unwrap_err(),
            Error::QueryRequiresIndex {
                query: "plan.selected"
            }
        );
    }
    assert!(Names::QUERY.requires_index());
    assemble(&[Names::QUERY], &[]).unwrap();
    assemble(&[SEQUENCE], BY_SEQUENCE).unwrap();
    assemble(&[EARLIER], BY_SEQUENCE).unwrap();
}

#[derive(WorthSchema)]
#[worth(
    entity = "plan.line",
    unique(number),
    unique(sku, revision),
    unique(team, cost),
    unique(priority)
)]
struct Line {
    number: i64,
    sku: BoundedString<16>,
    revision: i64,
    team: i64,
    #[worth(sensitive, index(unique))]
    cost: i64,
    priority: Option<i64>,
}

const LINE: QueryDecl = QueryDecl::new("plan.lookup", "plan.line")
    .public()
    .require_index();
const BY_NUMBER: QueryDecl = LINE.params(&[ParamDecl::new("number", Line::NUMBER, CompareOp::Eq)]);
const BY_SKU: QueryDecl = QueryDecl::new("plan.prefix", "plan.line")
    .public()
    .require_index()
    .params(&[ParamDecl::new("sku", Line::SKU, CompareOp::StartsWith)]);
const BY_PAIR: QueryDecl = LINE.params(&[
    ParamDecl::new("sku", Line::SKU, CompareOp::Eq),
    ParamDecl::new("revision", Line::REVISION, CompareOp::Eq),
]);

fn lines(
    queries: &'static [QueryDecl],
    indexes: &'static [IndexDecl],
) -> Result<ProgramDecl, Error> {
    let parts = ProgramParts::new()
        .entities(&[Line::ENTITY])
        .queries(queries)
        .indexes(indexes);
    ProgramDecl::assemble("plan.core", 1, &parts)
}

#[test]
fn open_unique_keys_share_one_ordered_probe_per_required_leading_field() {
    assert!(lines(&[], &[]).unwrap().indexes().is_empty());
    assert_eq!(lines(&[BY_NUMBER], &[]).unwrap().indexes().len(), 1);
    const BOTH: &[QueryDecl] = &[BY_SKU, BY_PAIR];
    assert_eq!(lines(BOTH, &[]).unwrap().indexes().len(), 1);
    const EXPLICIT: &[IndexDecl] = &[IndexDecl::new(
        "plan.by_sku",
        "plan.line",
        IndexKind::Ordered { fields: &[1, 2] },
    )];
    assert_eq!(lines(BOTH, EXPLICIT).unwrap().indexes(), EXPLICIT);
}

#[test]
fn a_unique_key_needs_an_open_tuple_and_a_required_leading_bound() {
    const CASES: &[&[QueryDecl]] = &[
        &[LINE.params(&[ParamDecl::new("cost", Line::COST, CompareOp::Eq)])],
        &[LINE.params(&[ParamDecl::new("team", Line::TEAM, CompareOp::Eq)])],
        &[LINE.params(&[ParamDecl::new("revision", Line::REVISION, CompareOp::Eq)])],
        &[LINE.params(&[ParamDecl::new("priority", Line::PRIORITY, CompareOp::Eq)])],
        &[LINE.params(&[ParamDecl::new("number", Line::NUMBER, CompareOp::Ne)])],
    ];
    for queries in CASES {
        assert_eq!(
            lines(queries, &[]).unwrap_err(),
            Error::QueryRequiresIndex {
                query: "plan.lookup"
            }
        );
    }
}
