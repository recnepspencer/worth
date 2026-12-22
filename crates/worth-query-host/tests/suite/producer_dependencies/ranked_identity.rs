//! A stage footprint binds to the producer it was registered for, and a
//! root footprint to its entity. Registering either one twice refuses the
//! open.

use super::super::fixture::config;
use super::nominal_identity::{Card, Drawer};
use worth_query_decl::{worth_program, BranchAuthorization, Footprint, RebacPolicy, WorthProducer};
use worth_query_host::{Error, Home, HomeBuilder, RamDisk, RamMedia};

#[derive(WorthProducer)]
#[worth(producer = "plan.extent", evaluation = fresh, output = u64, reads(Card), required,
    rank = Card::POSITION, owner = Card::DRAWER, stage = 0)]
pub struct Extent;

#[derive(WorthProducer)]
#[worth(producer = "plan.place", evaluation = fresh, output = u64, reads(Card), required,
    rank = Card::POSITION, owner = Card::DRAWER, footprint = Extent)]
pub struct Place;

worth_program! {
    pub struct Plan;
    name: "plan.program",
    entities: [Drawer, Card],
    producers: [Extent, Place],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn open(project: impl FnOnce(HomeBuilder<Plan>) -> HomeBuilder<Plan>) -> Result<(), Error> {
    let builder = Home::<Plan>::builder(RamMedia::new(&RamDisk::new()), config())
        .produce::<Extent, Card>(|r, id| r.field(id, Card::POSITION))
        .produce::<Place, Card>(|_, _| Ok(1));
    project(builder).open().map(drop)
}

fn keys(at: u64) -> Footprint {
    Footprint::Keys(vec![at])
}

#[test]
fn the_declared_stage_and_root_footprints_open() {
    open(|b| {
        b.footprint(Card::POSITION, keys)
            .stage_footprint::<Place>(1, |at| keys(at).into())
    })
    .unwrap();
}

#[test]
fn a_ranked_producer_without_its_stage_footprint_refuses_the_open() {
    assert!(matches!(
        open(|b| b),
        Err(Error::Unsupported { item: "plan.place", why })
            if why.contains("register stage_footprint with the declared producer")
    ));
}

#[test]
fn a_stage_or_root_footprint_registered_twice_refuses_the_open() {
    let twice = Err::<(), _>(("plan.place", "desk.card"));
    let stage = open(|b| {
        b.stage_footprint::<Place>(1, |at| keys(at).into())
            .stage_footprint::<Place>(2, |_| Footprint::All.into())
    });
    let root = open(|b| {
        b.footprint(Card::POSITION, keys)
            .footprint(Card::POSITION, |_| Footprint::All)
            .stage_footprint::<Place>(1, |at| keys(at).into())
    });
    let refused = |outcome: Result<(), Error>| match outcome {
        Err(Error::Unsupported {
            item,
            why: "is registered twice on one home",
        }) => item,
        other => panic!("{other:?}"),
    };
    assert_eq!(Err((refused(stage), refused(root))), twice);
}
