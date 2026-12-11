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
