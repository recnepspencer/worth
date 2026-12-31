//! A field holding an evolving type is never compared by its stored bytes.
//! A value written in an earlier layout reads back upgraded but stays
//! stored as written, so a byte comparison would miss it, and a byte order
//! would put equal values apart. Assembly refuses every declared byte
//! comparison or order of such a field: query parameters (`==`, `!=` and
//! `IN`), sort keys, filters, derived formulas and manual merge conditions.
//! The same declarations over a field holding no evolving type assemble.

use worth_query_decl::{
    lowering::OrderDecl, lowering::ParamDecl, lowering::ProgramParts, lowering::QueryDecl,
    Comparison, EntityDecl, Error, ProgramDecl, SortDirection, WorthBinaryValue, WorthEntity,
};

#[derive(Clone, Debug, PartialEq, WorthBinaryValue)]
#[worth(name = "acme.reading", version = 2)]
pub struct Reading {
    pub celsius: i32,
    #[worth(since = 2)]
    pub humidity: u8,
}

/// Holds an evolving type without evolving itself.
#[derive(Clone, Debug, PartialEq, WorthBinaryValue)]
#[worth(name = "acme.station")]
pub struct Station {
    pub reading: Reading,
}

#[derive(WorthEntity)]
#[worth(name = "acme.sensor")]
pub struct Sensor {
    pub rank: i64,
    pub reading: Reading,
    pub station: Option<Station>,
}

#[derive(WorthEntity)]
#[worth(name = "acme.twin")]
pub struct Twin {
    pub reading: Reading,
    pub baseline: Reading,
    #[worth(derived = "reading == baseline")]
    pub steady: bool,
}

#[derive(WorthEntity)]
#[worth(name = "acme.merged")]
pub struct Merged {
    #[worth(manual_when = "theirs != ours")]
    pub reading: Reading,
}

const SENSORS: &[EntityDecl] = &[Sensor::ENTITY];

fn refused_as(parts: &ProgramParts, item: &str, reason: &str) {
    match ProgramDecl::assemble("acme.program", 1, parts) {
        Err(Error::InvalidDeclaration {
            item: found,
            reason: why,
        }) => {
            assert_eq!(found, item);
            assert!(why.contains(reason), "`{why}` should mention `{reason}`");
        }
        other => panic!("expected a refusal of `{item}`, got {other:?}"),
    }
}

#[test]
fn query_parameters_and_sort_keys_never_read_a_field_holding_an_evolving_type() {
    const EQ: QueryDecl = QueryDecl::new("acme.by_reading", "acme.sensor")
        .public()
        .params(&[ParamDecl::new("reading", Sensor::READING, Comparison::Eq)]);
    const NE: QueryDecl = QueryDecl::new("acme.off_station", "acme.sensor")
        .public()
        .params(&[ParamDecl::new("station", Sensor::STATION, Comparison::Ne)]);
    const BY_EQ: ProgramParts = ProgramParts {
        entities: SENSORS,
        queries: &[EQ],
        ..ProgramParts::EMPTY
    };
    const BY_NE: ProgramParts = ProgramParts {
        entities: SENSORS,
        queries: &[NE],
        ..ProgramParts::EMPTY
    };
    refused_as(&BY_EQ, "acme.by_reading", "holding an evolving type");
    refused_as(&BY_NE, "acme.off_station", "holding an evolving type");
    const SORTED: QueryDecl = QueryDecl::new("acme.sorted", "acme.sensor")
        .public()
        .order(&[OrderDecl::new(Sensor::READING, SortDirection::Ascending)]);
    const BY_SORT: ProgramParts = ProgramParts {
        entities: SENSORS,
        queries: &[SORTED],
        ..ProgramParts::EMPTY
    };
    refused_as(
        &BY_SORT,
        "acme.sorted",
        "a sort key reads the bytes of a field holding an evolving type",
    );
    const RANKED: QueryDecl = QueryDecl::new("acme.ranked", "acme.sensor")
        .public()
        .order(&[OrderDecl::new(Sensor::RANK, SortDirection::Ascending)]);
    const BY_RANKED: ProgramParts = ProgramParts {
        entities: SENSORS,
        queries: &[RANKED],
        ..ProgramParts::EMPTY
    };
    assert!(ProgramDecl::assemble("acme.program", 1, &BY_RANKED).is_ok());
    const RANK: QueryDecl = QueryDecl::new("acme.by_rank", "acme.sensor")
        .public()
        .params(&[ParamDecl::new("rank", Sensor::RANK, Comparison::Eq)]);
    const BY_RANK: ProgramParts = ProgramParts {
        entities: SENSORS,
        queries: &[RANK],
        ..ProgramParts::EMPTY
    };
    assert!(ProgramDecl::assemble("acme.program", 1, &BY_RANK).is_ok());
}

#[test]
fn filters_formulas_and_manual_conditions_never_read_an_evolving_field() {
    const FILTERED: QueryDecl = QueryDecl::new("acme.steady", "acme.sensor")
        .public()
        .filter("reading == reading");
    const STEADY: ProgramParts = ProgramParts {
        entities: SENSORS,
        queries: &[FILTERED],
        ..ProgramParts::EMPTY
    };
    assert!(matches!(
        ProgramDecl::assemble("acme.program", 1, &STEADY),
        Err(Error::Filter { query, .. }) if query == "acme.steady"
    ));
    const RANKED: QueryDecl = QueryDecl::new("acme.ranked", "acme.sensor")
        .public()
        .filter("rank == rank");
    const BY_RANKS: ProgramParts = ProgramParts {
        entities: SENSORS,
        queries: &[RANKED],
        ..ProgramParts::EMPTY
    };
    assert!(ProgramDecl::assemble("acme.program", 1, &BY_RANKS).is_ok());
    const TWINS: ProgramParts = ProgramParts {
        entities: &[Twin::ENTITY],
        ..ProgramParts::EMPTY
    };
    refused_as(&TWINS, "acme.twin", "reading");
    const MERGED: ProgramParts = ProgramParts {
        entities: &[Merged::ENTITY],
        ..ProgramParts::EMPTY
    };
    refused_as(&MERGED, "reading", "holding an evolving type");
}
