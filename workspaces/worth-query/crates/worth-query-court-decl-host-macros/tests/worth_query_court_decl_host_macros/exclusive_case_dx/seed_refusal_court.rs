//! A seed that cannot store exactly one case of an installed group is refused
//! whole, by name, and opens no Home.
use worth_query_decl::facade::application_schema::fragment::DeclaredOneOf;
use worth_query_host::facade::primary_graph::{
    WorthQueryApplicationEntityKey, WorthQueryApplicationEntitySeed,
    WorthQueryPrimaryGraphInstallationDenial as Denial,
    WorthQueryPrimaryGraphInstallationDenialKind as Refusal,
};

use super::program;
use super::schema::*;

type Seed<E> = WorthQueryApplicationEntitySeed<SketchSchema, E>;

fn dimension() -> Seed<Dimension> {
    let key = WorthQueryApplicationEntityKey::new("dimension-9").unwrap();
    Seed::new(Dimension::reference(), key).field(DimensionRow::COL.id, 9)
}

fn assert_refused<E: 'static>(seed: Seed<E>, kind: Refusal, subject: &str) {
    let Err(refused) = program::open_seeded(|graph| graph.bind_entity(seed)) else {
        panic!("the seed must not open a Home");
    };
    let denial = std::iter::successors(Some(&refused as &dyn std::error::Error), |cause| {
        cause.source()
    })
    .find_map(|cause| cause.downcast_ref::<Denial>())
    .expect("the Home refusal preserves its graph installation cause");
    assert_eq!((denial.kind(), denial.subject()), (kind, subject));
}

#[test]
fn a_seed_writes_one_exclusive_group_once() {
    // The control: the same seed with one case opens.
    let control = dimension().one_of(&Kind::Free);
    program::open_seeded(|graph| graph.bind_entity(control))
        .unwrap_or_else(|denial| panic!("one case opens a Home: {denial}"));

    let angle = Kind::Angle { degrees: 30 };
    let degrees = kind_cases::AngleRow::COL.degrees;
    for twice in [
        dimension().one_of(&Kind::Free).one_of(&angle),
        dimension().one_of(&angle).one_of(&Kind::Free),
        dimension().one_of(&Kind::Free).one_of(&Kind::Free),
        // The same group through its columns, on either side of the value.
        dimension().field(degrees, 30).one_of(&Kind::Free),
        dimension().one_of(&Kind::Free).field(degrees, 30),
    ] {
        assert_refused(twice, Refusal::ConflictingSeedCase, KindCases::NAME);
    }
}

/// A fragment this program does not install. Its entity and group have the
/// names of installed ones.
mod strays {
    use super::super::schema::{Codecs, SketchSchema};
    use worth_query_decl::facade::{
        application_schema::{fragment::*, *},
        WorthQueryOneOf, WorthQueryRecord, WorthQuerySchema,
    };

    #[derive(Clone, Copy, WorthQuerySchema)]
    #[worth_query(
        fragment, name = "exclusive_case_dx_strays", bindings = Codecs,
        members(Dimension)
    )]
    pub struct Strays;

    #[derive(Clone, Copy, WorthQuerySchema)]
    #[worth_query(
        entity,
        aspects(StrayFacts, Exclusive<KindCases>),
        reference(SketchSchema, Strays)
    )]
    pub struct Dimension;

    #[derive(WorthQueryRecord)]
    #[worth_query(bindings = Codecs, aspect = StrayFacts, fragment = Strays, entity = Dimension)]
    pub struct StrayRow {
        pub id: u64,
    }

    #[derive(Clone, WorthQueryOneOf)]
    #[worth_query(bindings = Codecs, fragment = Strays, entity = Dimension)]
    pub enum Kind {
        Free,
        Angle { degrees: u64 },
    }
}

#[test]
fn a_group_of_a_fragment_that_is_not_installed_is_refused() {
    for kind in [strays::Kind::Free, strays::Kind::Angle { degrees: 30 }] {
        let key = WorthQueryApplicationEntityKey::new("dimension-9").unwrap();
        let seed = Seed::new(strays::Dimension::reference(), key).one_of(&kind);
        let group = <strays::KindCases as DeclaredOneOf>::NAME;
        assert_refused(seed, Refusal::InvalidSchemaMember, group);
    }
}
