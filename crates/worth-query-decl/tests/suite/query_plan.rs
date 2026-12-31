//! Required indexes must narrow the candidate set for every call.
use worth_query_decl::lowering::{Comparison, WorthEntity, WorthQuery};
use worth_query_decl::{
    lowering::IndexDecl, lowering::IndexKind, lowering::ParamDecl, lowering::ProgramParts,
    lowering::QueryDecl, lowering::QueryParam, lowering::QuerySource, BoundedString, Error,
    ProgramDecl, SpatialBox, WorthEntity, WorthQuery, WorthScalar,
};

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, WorthScalar)]
#[worth(name = "plan.row_name", max = 16)]
struct RowName(BoundedString<16>);

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, WorthScalar)]
#[worth(name = "plan.sku", max = 16)]
struct PlanSku(BoundedString<16>);

#[derive(WorthEntity)]
#[worth(name = "plan.row")]
struct Row {
    #[worth(index(ordered))]
    name: RowName,
    sequence: i64,
    #[worth(sensitive)]
    cost: i64,
    priority: Option<i64>,
}

#[derive(WorthQuery)]
#[worth(name = "plan.names", from = Row, public, require_index)]
struct Names {
    #[worth(cmp = "starts_with")]
    name: RowName,
}

const REQUIRED: QueryDecl = QueryDecl::new("plan.selected", "plan.row")
    .public()
    .require_index();
const SEQUENCE: QueryDecl =
    REQUIRED.params(&[ParamDecl::new("sequence", Row::SEQUENCE, Comparison::Eq)]);
const EARLIER: QueryDecl =
    REQUIRED.params(&[ParamDecl::new("sequence", Row::SEQUENCE, Comparison::Lt)]);
const COST: QueryDecl = REQUIRED.params(&[ParamDecl::new("cost", Row::COST, Comparison::Eq)]);
const OPTIONAL: QueryDecl =
    REQUIRED.params(&[ParamDecl::new("priority", Row::PRIORITY, Comparison::Eq)]);
const UNEQUAL: QueryDecl =
    REQUIRED.params(&[ParamDecl::new("sequence", Row::SEQUENCE, Comparison::Ne)]);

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

#[derive(WorthEntity)]
#[worth(
    name = "plan.line",
    unique(number),
    unique(sku, revision),
    unique(team, cost),
    unique(priority)
)]
struct Line {
    number: i64,
    sku: PlanSku,
    revision: i64,
    team: i64,
    #[worth(sensitive, index(unique))]
    cost: i64,
    priority: Option<i64>,
}

const LINE: QueryDecl = QueryDecl::new("plan.lookup", "plan.line")
    .public()
    .require_index();
const BY_NUMBER: QueryDecl = LINE.params(&[ParamDecl::new("number", Line::NUMBER, Comparison::Eq)]);
const BY_SKU: QueryDecl = QueryDecl::new("plan.prefix", "plan.line")
    .public()
    .require_index()
    .params(&[ParamDecl::new("sku", Line::SKU, Comparison::StartsWith)]);
const BY_PAIR: QueryDecl = LINE.params(&[
    ParamDecl::new("sku", Line::SKU, Comparison::Eq),
    ParamDecl::new("revision", Line::REVISION, Comparison::Eq),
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
        &[LINE.params(&[ParamDecl::new("cost", Line::COST, Comparison::Eq)])],
        &[LINE.params(&[ParamDecl::new("team", Line::TEAM, Comparison::Eq)])],
        &[LINE.params(&[ParamDecl::new("revision", Line::REVISION, Comparison::Eq)])],
        &[LINE.params(&[ParamDecl::new("priority", Line::PRIORITY, Comparison::Eq)])],
        &[LINE.params(&[ParamDecl::new("number", Line::NUMBER, Comparison::Ne)])],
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

#[derive(WorthEntity)]
#[worth(name = "plan.zone")]
struct Zone {
    floor: i64,
    #[worth(sensitive)]
    wing: i64,
    area: SpatialBox<2>,
    #[worth(sensitive)]
    vault: SpatialBox<2>,
}

#[derive(WorthQuery)]
#[worth(name = "plan.floor", from = Zone, public, require_index)]
struct OnFloor {
    floor: i64,
    #[worth(overlaps, within = floor)]
    area: SpatialBox<2>,
}

#[derive(WorthQuery)]
#[worth(name = "plan.floors", from = Zone, public, require_index)]
struct OnFloors {
    #[worth(on = floor, cmp = "in")]
    floors: Vec<i64>,
    #[worth(overlaps, within = floor)]
    area: SpatialBox<2>,
}

#[derive(WorthQuery)]
#[worth(name = "plan.first", from = Zone, public, require_index, filter = "floor == 1")]
struct OnFirstFloor {
    #[worth(on = floor, cmp = "in")]
    floors: Vec<i64>,
    #[worth(overlaps, within = floor)]
    area: SpatialBox<2>,
}

#[derive(WorthQuery)]
#[worth(name = "plan.wing", from = Zone, public, require_index)]
struct InWing {
    wing: i64,
    #[worth(overlaps, within = wing)]
    area: SpatialBox<2>,
}

const VAULTS: QueryDecl = QueryDecl::new("plan.vaults", "plan.zone")
    .public()
    .params(&[ParamDecl::overlaps("vault", Zone::VAULT, None)]);
const REQUIRED_VAULTS: QueryDecl = VAULTS.require_index();

const fn spatial(name: &'static str, field: u16, partition: Option<u16>) -> IndexDecl {
    IndexDecl::new(name, "plan.zone", IndexKind::Spatial { field, partition })
}
const BY_FLOOR: IndexDecl = spatial("plan.by_floor", 2, Some(0));
const BY_WING: IndexDecl = spatial("plan.by_wing", 2, Some(1));
const BY_VAULT: IndexDecl = spatial("plan.by_vault", 3, None);
const FLOORS: IndexDecl = IndexDecl::new(
    "plan.floors_listed",
    "plan.zone",
    IndexKind::Ordered { fields: &[0] },
);

fn zones(
    queries: &'static [QueryDecl],
    indexes: &'static [IndexDecl],
) -> Result<ProgramDecl, Error> {
    let parts = ProgramParts::new()
        .entities(&[Zone::ENTITY])
        .queries(queries)
        .indexes(indexes);
    ProgramDecl::assemble("plan.core", 1, &parts)
}

#[test]
fn a_partitioned_box_satisfies_a_required_index_only_within_one_partition() {
    zones(&[OnFloor::QUERY], &[BY_FLOOR]).unwrap();
    // Two members name two partitions, and the index answers within one.
    assert_eq!(
        zones(&[OnFloors::QUERY], &[BY_FLOOR]).unwrap_err(),
        Error::QueryRequiresIndex {
            query: "plan.floors"
        }
    );
    // Another index may narrow every such call by itself, and a constant
    // of the filter leaves one partition whatever the members are.
    zones(&[OnFloors::QUERY], &[BY_FLOOR, FLOORS]).unwrap();
    let program = zones(&[OnFirstFloor::QUERY], &[BY_FLOOR]).unwrap();
    let window = SpatialBox::<2>::new([0.; 2], [1.; 2]).unwrap();
    let floors = vec![1, 2];
    let params = OnFirstFloor {
        floors,
        area: window,
    }
    .into_params()
    .unwrap();
    let bound = program.query_access("plan.first").unwrap().bind(&params);
    assert!(bound.narrows(), "{:?}", bound.source());
}

#[test]
fn a_withheld_partition_or_box_never_satisfies_a_required_index() {
    const CASES: [(&[QueryDecl], &[IndexDecl], &str); 2] = [
        (&[InWing::QUERY], &[BY_WING], "plan.wing"),
        (&[REQUIRED_VAULTS], &[BY_VAULT], "plan.vaults"),
    ];
    for (queries, indexes, query) in CASES {
        let refused = zones(queries, indexes).map(|_| query);
        assert_eq!(refused, Err(Error::QueryRequiresIndex { query }));
    }
    // Unrequired, the plan says it scans.
    let program = zones(&[VAULTS], &[BY_VAULT]).unwrap();
    let window = SpatialBox::<2>::new([0.; 2], [1.; 2]).unwrap();
    let params = [QueryParam::Scalar(Some(
        worth_query_decl::lowering::FieldType::to_value(window).unwrap(),
    ))];
    let bound = program.query_access("plan.vaults").unwrap().bind(&params);
    assert_eq!(bound.source(), &QuerySource::Scan);
}

#[test]
fn a_shared_unique_probe_has_the_same_name_in_either_query_order() {
    let first = lines(&[BY_SKU, BY_PAIR], &[]).unwrap();
    let second = lines(&[BY_PAIR, BY_SKU], &[]).unwrap();
    assert_eq!(first.indexes(), second.indexes());
    assert_eq!(first.indexes().first().unwrap().name(), "plan.lookup");
}

#[derive(WorthEntity)]
#[worth(name = "plan.item", unique(code), unique(sku), unique(number))]
struct Item {
    number: i64,
    sku: i64,
    code: i64,
}

#[test]
fn equally_flexible_queries_choose_probes_by_ordered_candidate_lists() {
    const FIRST: QueryDecl = QueryDecl::new("plan.first", "plan.item")
        .public()
        .require_index();
    const LAST: QueryDecl = QueryDecl::new("plan.last", "plan.item")
        .public()
        .require_index();
    const NUMBER: ParamDecl = ParamDecl::new("number", Item::NUMBER, Comparison::Eq);
    const SKU: ParamDecl = ParamDecl::new("sku", Item::SKU, Comparison::Eq);
    const CODE: ParamDecl = ParamDecl::new("code", Item::CODE, Comparison::Eq);
    const CASES: &[&[QueryDecl]] = &[
        &[FIRST.params(&[SKU, CODE]), LAST.params(&[NUMBER, SKU])],
        &[FIRST.params(&[NUMBER, SKU]), LAST.params(&[SKU, CODE])],
        &[LAST.params(&[NUMBER, SKU]), FIRST.params(&[SKU, CODE])],
    ];
    // [number, sku] chooses number first. Visiting [sku, code] first
    // would instead make both queries share sku.
    for queries in CASES {
        let parts = ProgramParts::new()
            .entities(&[Item::ENTITY])
            .queries(queries);
        let program = ProgramDecl::assemble("plan.core", 1, &parts).unwrap();
        let probes: Vec<_> = program.indexes().iter().map(IndexDecl::kind).collect();
        assert_eq!(
            probes,
            [
                IndexKind::Ordered { fields: &[0] },
                IndexKind::Ordered { fields: &[1] }
            ]
        );
    }
}
