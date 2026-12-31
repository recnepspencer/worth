//! Every causal read of one pinned snapshot answers from one derived graph,
//! under whatever authority stands at that read. The pinned commit is no
//! head here, so opening its graph runs each producer again: the runs count
//! the graphs opened.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use worth_query_ops::PinnedSnapshotOpsExt;

use worth_query_decl::{
    worth_program, Ability, BranchAuthorization, EntityRef, RebacPolicy, WorthEntity, WorthProducer,
};
use worth_query_host::{Acted, Draft, Error, GrantTarget, Home, PinnedSnapshot, Run, Session};
use worth_query_open::{RamDisk, RamMedia};
use worth_query_ops::CausalBudget;

use super::fixture::{config, grant, principal, OWNER, SCOPE, VIEWER};

/// A plate whose folded width is open and whose price is sensitive.
#[derive(WorthEntity)]
#[worth(name = "press.plate")]
pub struct Plate {
    pub width: i64,
    #[worth(derived = "width + 2")]
    pub folded: i64,
    #[worth(sensitive, derived = "folded * 3")]
    pub price: i64,
}

/// Disclosed through its plate, so relation edges decide what is read and
/// every read of a pin collects its own evidence.
#[derive(WorthEntity)]
#[worth(name = "press.hole", disclosed_with = Plate)]
pub struct Hole {
    pub plate: EntityRef<Plate>,
}

#[derive(WorthProducer)]
#[worth(name = "press.weigh", subject = Plate, output = u64, reads(Plate::WIDTH))]
pub struct Weigh;

#[worth_query_host::action(name = "press.seed_plates", writes(Plate, Hole))]
pub fn seed_plates(
    w: &mut Draft<'_, Press, SeedPlates>,
    count: u32,
) -> Result<Vec<EntityRef<Plate>>, Error> {
    let mut plates = Vec::with_capacity(count as usize);
    for width in 0..count {
        let plate = w.insert(Plate {
            width: i64::from(width),
            folded: 0,
            price: 0,
        })?;
        w.insert(Hole { plate })?;
        plates.push(plate);
    }
    Ok(plates)
}

#[worth_query_host::action(name = "press.widen_plate", writes(Plate))]
pub fn widen_plate(
    w: &mut Draft<'_, Press, WidenPlate>,
    plate: EntityRef<Plate>,
    width: i64,
) -> Result<(), Error> {
    w.set(plate, Plate::WIDTH, width)
}

#[worth_query_host::action(name = "press.replace_plate", writes(Plate))]
pub fn replace_plate(
    w: &mut Draft<'_, Press, ReplacePlate>,
    old: EntityRef<Plate>,
    width: i64,
) -> Result<EntityRef<Plate>, Error> {
    w.delete(old)?;
    w.insert(Plate {
        width,
        folded: 0,
        price: 0,
    })
}

worth_program! {
    pub struct Press;
    name: "press.core",



    declare: [Plate, Hole, Weigh, SeedPlates, WidenPlate, ReplacePlate],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

const PLATES: usize = 54;
const BUDGET: CausalBudget = CausalBudget {
    max_depth: 4,
    max_nodes: 8,
};

type Cells = Vec<(
    worth_query_decl::EntityId,
    worth_query_decl::lowering::FieldId,
)>;

struct World {
    home: Home<Press>,
    owner: Session<Press>,
    plates: Vec<EntityRef<Plate>>,
    runs: Arc<AtomicUsize>,
}

impl World {
    fn new() -> Self {
        let runs = Arc::new(AtomicUsize::new(0));
        let weighed = runs.clone();
        let home =
            worth_query_open::HomeBuilder::<Press>::new(RamMedia::new(&RamDisk::new()), config())
                .bind_producer::<Weigh>(move |r, plate| {
                    weighed.fetch_add(1, Ordering::SeqCst);
                    Ok(r.read_field(plate, Plate::WIDTH)?.unsigned_abs())
                })
                .open()
                .unwrap()
                .0;
        let owner = home.session(principal(&home, "owner", OWNER)).unwrap();
        let plates = owner
            .act(Run::fresh(SeedPlates {
                count: PLATES as u32,
            }))
            .and_then(Acted::executed)
            .unwrap()
            .0;
        Self {
            home,
            owner,
            plates,
            runs,
        }
    }

    fn widen(&self, plate: EntityRef<Plate>) {
        self.owner
            .act(Run::fresh(WidenPlate { plate, width: 9 }))
            .and_then(Acted::executed)
            .unwrap();
    }

    fn runs<T>(&self, read: impl FnOnce() -> T) -> (T, usize) {
        let before = self.runs.load(Ordering::SeqCst);
        let answer = read();
        (answer, self.runs.load(Ordering::SeqCst) - before)
    }

    fn impacts(&self, pin: impl Fn() -> PinnedSnapshot<Press>) -> Vec<Cells> {
        let ask = |&plate| pin().impact(plate, Plate::WIDTH, BUDGET).unwrap().derived;
        self.plates.iter().map(ask).collect()
    }
}

/// What a reader cleared for `price`, or not, sees each width affect.
fn affected(plates: &[EntityRef<Plate>], price: bool) -> Vec<Cells> {
    let cells = |plate: &EntityRef<Plate>| {
        let mut cells = vec![(plate.id(), Plate::FOLDED.id())];
        cells.extend(price.then(|| (plate.id(), Plate::PRICE.id())));
        cells
    };
    plates.iter().map(cells).collect()
}

#[test]
fn an_impact_of_every_plate_on_one_pin_settles_its_past_commit_once() {
    let world = World::new();
    let past = world.owner.pin().unwrap().commit();
    world.widen(world.plates[0]);
    let open = || {
        world
            .owner
            .pin_at(worth_query_host::PinTarget::Commit(past))
            .unwrap()
    };
    let alone = open();
    let one = || alone.impact(world.plates[0], Plate::WIDTH, BUDGET).unwrap();
    let (_, once) = world.runs(one);
    assert_eq!(once, PLATES);

    let pin = open();
    let (shared, runs) = world.runs(|| {
        let shared = world.impacts(|| pin.clone());
        for &plate in &world.plates {
            let cause = pin.why_derived(plate, Plate::PRICE, BUDGET).unwrap();
            assert_eq!(cause.unwrap().edges.len(), 2);
        }
        shared
    });
    assert_eq!(runs, once, "one graph for {PLATES} plates, both ways");
    assert_eq!(shared, world.impacts(open));
    assert_eq!(shared, affected(&world.plates, true));
}

#[test]
fn a_revocation_reaches_a_pin_whose_graph_is_already_open() {
    let world = World::new();
    let auditor = principal(&world.home, "auditor", VIEWER);
    let (label, target) = ("prices", GrantTarget::Scope(SCOPE));
    let sensitive = &[Ability::ReadSensitive];
    grant(&world.home, (label, auditor), sensitive, target);
    let viewer = principal(&world.home, "viewer", VIEWER);
    let [audit, view] = [auditor, viewer].map(|who| world.home.session(who).unwrap());
    let (audit, view) = (audit.pin().unwrap(), view.pin().unwrap());
    let [priced, open] = [true, false].map(|price| affected(&world.plates, price));
    for _ in 0..2 {
        assert_eq!(world.impacts(|| audit.clone()), priced);
        assert_eq!(world.impacts(|| view.clone()), open);
    }
    let price = |pin: &PinnedSnapshot<Press>| {
        let cause = pin.why_derived(world.plates[0], Plate::PRICE, BUDGET);
        cause.unwrap().is_some()
    };
    assert_eq!((price(&audit), price(&view)), (true, false));

    let id = worth_query_host::grant_named(label.as_bytes());
    world.home.govern(|tx| tx.revoke(target, id)).unwrap();
    assert_eq!(world.impacts(|| audit.clone()), open);
    assert_eq!((price(&audit), price(&view)), (false, false));
}

#[test]
fn a_new_pin_answers_from_its_own_commit() {
    let world = World::new();
    let plate = world.plates[0];
    let before = world.owner.pin().unwrap();
    let old = world.impacts(|| before.clone());
    let added = world
        .owner
        .act(Run::fresh(ReplacePlate {
            old: plate,
            width: 1,
        }))
        .and_then(Acted::executed)
        .unwrap()
        .0;
    let after = world.owner.pin().unwrap();
    let derived =
        |pin: &PinnedSnapshot<Press>, id| pin.impact(id, Plate::WIDTH, BUDGET).unwrap().derived;
    assert!(derived(&after, plate).is_empty());
    assert_eq!(derived(&after, added), affected(&[added], true)[0]);
    assert!(derived(&before, added).is_empty());
    assert_eq!(world.impacts(|| before.clone()), old);
}
