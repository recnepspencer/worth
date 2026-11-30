//! A seed cannot attach Store content, so it refuses a case that references it.
use worth_foundational::facade::ContentRefId;
use worth_query_host::{
    facade::{
        admission::authenticated_principal::WorthQueryAdmissionClock,
        primary_graph::{
            WorthQueryApplicationEntityKey, WorthQueryApplicationEntitySeed,
            WorthQueryPrimaryGraphInstallationDenial as Denial,
            WorthQueryPrimaryGraphInstallationDenialKind as Refusal,
        },
    },
    Home,
};

use super::program::{self, SketchProgram};
use super::schema::*;

#[test]
fn a_seed_refuses_a_case_whose_column_references_content() {
    let seed = WorthQueryApplicationEntitySeed::new(
        Sketch::reference(),
        WorthQueryApplicationEntityKey::new("sketch-9").unwrap(),
    )
    .field(SketchRow::COL.id, 9)
    .one_of(&Solve::Constrained {
        degrees_of_freedom: 2,
        certificate: ContentRefId([7; 32]),
    });
    let clock = WorthQueryAdmissionClock::system();
    let config = program::config(&clock, |graph| graph.bind_entity(seed));
    let Err(refused) = Home::<SketchProgram>::open_memory(config) else {
        panic!("the seed must not open a Home");
    };
    let denial = std::iter::successors(Some(&refused as &dyn std::error::Error), |cause| {
        cause.source()
    })
    .find_map(|cause| cause.downcast_ref::<Denial>())
    .expect("the Home refusal preserves its graph installation cause");
    assert_eq!(denial.kind(), Refusal::SeedContentUnsupported);
    let column = "Sketch.Constrained.Certificate";
    assert!(denial.subject().ends_with(column), "{}", denial.subject());
}
