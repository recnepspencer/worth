//! A stage footprint binds to the producer it was registered for, and a
//! root footprint to its entity. Registering either one twice refuses the
//! open.

use super::super::fixture::config;
use super::nominal_identity::{Card, Drawer};
use worth_query_decl::lowering::Footprint;
use worth_query_decl::{worth_program, BranchAuthorization, RebacPolicy, WorthProducer};
use worth_query_host::Error;
use worth_query_open::{HomeBuilder, RamDisk, RamMedia};

#[derive(WorthProducer)]
#[worth(name = "plan.extent", subject = Card, output = u64, rank = Card::POSITION, owner = Card::DRAWER, reads(Card::POSITION))]
pub struct Extent;

#[derive(WorthProducer)]
#[worth(name = "plan.place", subject = Card, output = u64, rank = Card::POSITION, owner = Card::DRAWER, footprint = Extent, reads(Card::POSITION))]
pub struct Place;

worth_program! {
    pub struct Plan;
    name: "plan.program",


    declare: [Drawer, Card, Extent, Place],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn open(project: impl FnOnce(HomeBuilder<Plan>) -> HomeBuilder<Plan>) -> Result<(), Error> {
    let builder =
        worth_query_open::HomeBuilder::<Plan>::new(RamMedia::new(&RamDisk::new()), config())
            .bind_producer::<Extent>(|r, id| Ok(r.read_field(id, Card::POSITION)?))
            .bind_producer::<Place>(|_, _| Ok(1));
    project(builder).open().map(drop)
}

fn keys(at: u64) -> Footprint {
    Footprint::Keys(vec![at])
}

#[test]
fn the_declared_stage_and_root_footprints_open() {
    open(|b| {
        b.bind_footprint(Card::POSITION, 1, keys)
            .bind_stage_footprint::<Place>(1, |at| keys(at).into())
    })
    .unwrap();
}

#[test]
fn a_ranked_producer_without_its_stage_footprint_refuses_the_open() {
    assert!(matches!(
        open(|b| b.bind_footprint(Card::POSITION, 1, keys)),
        Err(ref __e) if __e.code() == "HOST_RANKED_FOOTPRINT"));
}

#[test]
fn a_stage_or_root_footprint_registered_twice_refuses_the_open() {
    let twice = Err::<(), _>(("plan.place", "desk.card"));
    let stage = open(|b| {
        b.bind_stage_footprint::<Place>(1, |at| keys(at).into())
            .bind_stage_footprint::<Place>(2, |at| keys(at).into())
    });
    let root = open(|b| {
        b.bind_footprint(Card::POSITION, 1, keys)
            .bind_footprint(Card::POSITION, 1, keys)
            .bind_stage_footprint::<Place>(1, |at| keys(at).into())
    });
    let refused =
        |outcome: Result<(), Error>| match outcome.map_err(worth_query_runtime::error_into_inner) {
            Err(worth_query_runtime::ErrorInner::Unsupported {
                item,
                why: "is registered twice on one home",
            }) => item,
            other => panic!("{other:?}"),
        };
    assert_eq!(Err((refused(stage), refused(root))), twice);
}

#[test]
fn a_stage_projection_cannot_cover_an_unbound_root_producer() {
    assert!(matches!(
        open(|b| b.bind_stage_footprint::<Place>(1, |at| keys(at).into())),
        Err(ref __e) if __e.code() == "HOST_RANKED_FOOTPRINT"));
}

#[derive(WorthProducer)]
#[worth(name = "plan.audit", subject = Card, output = u64, rank = Card::POSITION, owner = Card::DRAWER, footprint = global("inspect every card in the drawer"), reads(Card::POSITION))]
pub struct Audit;
worth_program! {
    pub struct Siblings;
    name: "plan.siblings",


    declare: [Drawer, Card, Audit, Extent],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn a_global_sibling_does_not_grant_a_default_footprint() {
    let opened =
        worth_query_open::HomeBuilder::<Siblings>::new(RamMedia::new(&RamDisk::new()), config())
            .bind_producer::<Audit>(|_, _| unreachable!())
            .bind_producer::<Extent>(|_, _| unreachable!())
            .open();
    assert!(matches!(
        opened,
        Err(ref __e) if __e.code() == "HOST_RANKED_FOOTPRINT"));
}
