//! A producer that hides its own refused charge produces nothing: neither an
//! output nor a refusal is kept, and the request ends with the stop.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, ProducerRefusal, RebacPolicy, WorthAction,
    WorthEntity, WorthProducer,
};
use worth_query_host::{
    Acted, BranchId, ChargedBytes, Error, Home, Run, Session, SnapshotRead, MAIN,
};
use worth_query_open::{RamDisk, RamMedia};

use crate::suite::fixture::{budget, config, principal, OWNER};

#[derive(WorthEntity)]
#[worth(name = "stock.bay")]
pub struct Bay {
    pub pallets: u64,
}

#[derive(Clone, Debug, Eq, PartialEq, ProducerRefusal)]
#[worth(name = "stock.uncounted")]
pub enum Uncounted {
    #[worth(say = "nobody counted")]
    NobodyCounted,
}

#[derive(WorthProducer)]
#[worth(name = "stock.count", refusal = Uncounted, subject = Bay, output = u64, reads(Bay::PALLETS))]
pub struct Count;

#[derive(WorthAction)]
#[worth(name = "stock.move", writes(Bay))]
pub struct Move {}

#[worth_query_host::action(name = "stock.program.set_bay_pallets", writes(Bay::PALLETS))]
pub fn set_bay_pallets(
    d: &mut worth_query_host::Draft<'_, Stock, SetBayPallets>,
    row: worth_query_decl::EntityRef<Bay>,
    value: u64,
) -> Result<(), worth_query_host::Error> {
    d.set(row, Bay::PALLETS, value)
}

#[worth_query_host::action(name = "stock.program.act_world", writes(Bay))]
pub fn act_world(
    d: &mut worth_query_host::Draft<'_, Stock, ActWorld>,
) -> Result<
    (
        worth_query_decl::EntityRef<Bay>,
        worth_query_decl::EntityRef<Bay>,
    ),
    worth_query_host::Error,
> {
    Ok((d.insert(Bay { pallets: 1 })?, d.insert(Bay { pallets: 1 })?))
}

worth_program! {
    pub struct Stock;
    name: "stock.program",


    declare: [Bay, Count, Move, SetBayPallets, ActWorld],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// Far more than settling these few bays spends otherwise.
const CEILING: u64 = 1 << 20;
const EXCESS: u64 = 1 << 40;

/// What the producer charges, and whether it then refuses its bay.
#[derive(Clone, Default)]
struct Script {
    units: Arc<AtomicU64>,
    refuses: Arc<AtomicBool>,
    runs: Arc<AtomicU64>,
}

struct World {
    _home: Home<Stock>,
    session: Session<Stock>,
    bay: EntityRef<Bay>,
    feature: BranchId,
    script: Script,
}

fn put(session: &Session<Stock>, bay: EntityRef<Bay>, pallets: u64) {
    session
        .act(Run::fresh(SetBayPallets {
            row: bay,
            value: pallets,
        }))
        .and_then(Acted::executed)
        .unwrap();
}

/// A feature branch that moved seven pallets into a bay, and a session whose
/// own branch moved on elsewhere.
fn world() -> World {
    let script = Script::default();
    let told = script.clone();
    let config = config().execution(worth_query_open::ExecutionProfile {
        merge_reviews: budget(CEILING, 1 << 30),
        ..Default::default()
    });
    let (home, _) =
        worth_query_open::HomeBuilder::<Stock>::new(RamMedia::new(&RamDisk::new()), config)
            .bind_producer::<Count>(move |reads, bay| {
                told.runs.fetch_add(1, Ordering::SeqCst);
                let _ = reads.with_work(|_, work| {
                    Ok(work.charge(told.units.load(Ordering::SeqCst), ChargedBytes::ZERO)?)
                });
                match told.refuses.load(Ordering::SeqCst) {
                    true => Err(Uncounted::NobodyCounted.into()),
                    false => Ok(reads.read_field(bay, Bay::PALLETS)?),
                }
            })
            .open()
            .unwrap();
    let session = home.session(principal(&home, "keeper", OWNER)).unwrap();
    let ((bay, other), _) = session
        .act(Run::fresh(ActWorld {}))
        .and_then(Acted::executed)
        .unwrap();
    let feature = session.branches().create("feature").unwrap();
    session.branches().switch(feature).unwrap();
    put(&session, bay, 7);
    session.branches().switch(MAIN).unwrap();
    put(&session, other, 2);
    World {
        _home: home,
        session,
        bay,
        feature,
        script,
    }
}

impl World {
    fn preview(&self) -> Result<(), Error> {
        let branches = self.session.branches();
        branches
            .review(worth_query_host::ReviewTarget::Merge(self.feature))
            .map(drop)
    }

    fn count(&self) -> Result<Option<u64>, Error> {
        self.session.pin()?.output::<Count>(self.bay)
    }
}

#[test]
fn a_producer_that_hides_its_overcharge_ends_the_preview_and_keeps_nothing() {
    let world = world();
    let head = world.session.pin().unwrap().commit();
    world.script.units.store(EXCESS, Ordering::SeqCst);
    for refuses in [false, true] {
        world.script.refuses.store(refuses, Ordering::SeqCst);
        let before = world.script.runs.load(Ordering::SeqCst);
        assert_eq!(
            world.preview().unwrap_err().interruption(),
            Some(worth_query_host::Interruption::BudgetExceeded),
            "refuses: {refuses}"
        );
        // Nothing the stopped producer answered is found again.
        assert!(world.script.runs.load(Ordering::SeqCst) > before);
    }
    assert_eq!(world.session.pin().unwrap().commit(), head);
    assert_eq!(world.count().unwrap(), Some(1));
    world.script.units.store(16, Ordering::SeqCst);
    world.script.refuses.store(false, Ordering::SeqCst);
    let before = world.script.runs.load(Ordering::SeqCst);
    world.preview().unwrap();
    assert!(world.script.runs.load(Ordering::SeqCst) > before);
    let branches = world.session.branches();
    branches.merge_branch(world.feature, None, None).unwrap();
    assert_eq!(world.count().unwrap(), Some(7));
}
