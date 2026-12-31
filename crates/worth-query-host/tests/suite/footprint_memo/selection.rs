use crate::suite::fixture::{config, grant, principal, EDITOR, OWNER, SCOPE, VIEWER};
use crate::suite::one_job::{runs, AskOnce, SaveOnce};
use std::sync::{Arc, Mutex};
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityId, EntityRef, IndexProbe, RebacPolicy, SpatialBox,
    WorthAction, WorthBinaryValue, WorthEntity, WorthMultikeyIndex, WorthProducer, WorthProjection,
};
use worth_query_host::Stop;
use worth_query_host::{
    Acted, CancellationSource, Draft, Error, GrantTarget, Home, HomeConfig, Media, MemoBudget,
    RamDisk, RamMedia, Run, Session, MAIN,
};

#[derive(WorthEntity)]
#[worth(name = "stock.item")]
pub struct Item {
    sku: u64,
    tare_grams: u64,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "stock.kit_line", from = Item, to = Item)]
pub struct KitLine;

type Id = EntityRef<Item>;

/// Which codes are wanted.
#[derive(Clone, Copy, Debug, PartialEq, WorthBinaryValue, worth_query_decl::WorthQuestion)]
#[worth(name = "stock.wanted")]
#[repr(u8)]
pub enum Wanted {
    /// Those of a kit's components together.
    Kit(Id) = 1,
    /// That of an item, or seven where it is unknown.
    OrSeven(Id) = 2,
    /// One where the item exists.
    Exists(Id) = 3,
    /// That of an item and of another that may be missing, projected.
    Pair(Id, Id) = 4,
    /// That of an item, interrupted before it is answered. The number tells
    /// attempts apart.
    Interrupted(Id, u64) = 5,
}

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "stock.codes", question = Wanted, output = u64, memo(Item::SKU), reads(Item::SKU), outgoing(KitLine))]
pub struct Codes;

#[derive(WorthAction)]
#[worth(name = "stock.edit", writes(Item, KitLine))]
pub struct Edit {}

worth_program! {
    pub struct Stockroom;
    name: "stockroom", entities: [Item], relations: [KitLine], actions: [Edit],
    recipes: [Codes], authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn open(disk: &RamDisk) -> Home<Stockroom> {
    interrupted(disk, config(), &Interrupt::default())
}

/// What interrupts the request of a [`Wanted::Interrupted`].
type Interrupt = Arc<Mutex<Option<CancellationSource>>>;

fn interrupted(disk: &RamDisk, config: HomeConfig, interrupt: &Interrupt) -> Home<Stockroom> {
    let interrupt = interrupt.clone();
    let home = Home::<Stockroom>::builder(RamMedia::new(disk), config);
    let home = home.recipe::<Codes>(move |r, wanted| {
        Ok(match *wanted {
            Wanted::Kit(kit) => {
                let mut sum = 0;
                for id in r.neighbors::<KitLine>(kit, 10)? {
                    sum += r.project::<Code>(id)?.sku;
                }
                sum
            }
            Wanted::OrSeven(id) => r.field(id, Item::SKU)?.present().unwrap_or(7),
            Wanted::Exists(id) => u64::from(r.exists(id)?),
            Wanted::Pair(kit, missing) => {
                let mut sum = r.project::<Code>(kit)?.sku;
                for (id, code) in r.project_many::<Code>(&[missing])? {
                    assert_eq!(code.sku, r.project::<Code>(id)?.sku);
                    sum += code.sku;
                }
                sum
            }
            Wanted::Interrupted(id, _) => {
                let answer = r.project::<Code>(id)?.sku;
                let interrupt = interrupt.lock().unwrap();
                interrupt.as_ref().unwrap().cancel();
                answer
            }
        })
    });
    home.open().unwrap().0
}

/// The answer on the head, and how often its recipe ran for it.
fn asked(home: &Home<Stockroom>, s: &Session<Stockroom>, wanted: Wanted) -> (u64, u64) {
    let pin = s.pin().unwrap();
    let ask = || pin.once::<Codes>(wanted).unwrap();
    runs::<_, Codes, _>(home, &pin, ask)
}

fn edit<T>(
    s: &Session<Stockroom>,
    f: impl FnMut(&mut Draft<'_, Stockroom, Edit>) -> Result<T, Error>,
) -> T {
    s.act::<Edit, _>(Run::Fresh, s.principal(), None, f)
        .and_then(Acted::executed)
        .unwrap()
        .0
}

fn item(sku: u64) -> Item {
    Item { sku, tare_grams: 0 }
}

#[test]
fn discovered_components_depend_on_membership_and_only_the_field_read() {
    let home = open(&RamDisk::new());
    let s = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let (kit, a, b) = edit(&s, |d| {
        let kit = d.insert(item(1))?;
        let a = d.insert(item(2))?;
        let b = d.insert(item(3))?;
        d.relate::<KitLine>(kit, a)?;
        d.relate::<KitLine>(kit, b)?;
        Ok((kit, a, b))
    });
    let read = || asked(&home, &s, Wanted::Kit(kit));
    assert_eq!(read(), (5, 1));
    for weight in 1..=50 {
        edit(&s, |d| d.set(a, Item::TARE_GRAMS, weight));
        assert_eq!(read(), (5, 0));
    }
    edit(&s, |d| d.set(kit, Item::SKU, 11));
    assert_eq!(read(), (5, 0));
    edit(&s, |d| d.unrelate::<KitLine>(kit, b));
    assert_eq!(read(), (2, 1));
    edit(&s, |d| d.set(a, Item::SKU, 8));
    assert_eq!(read(), (8, 1));
}

// A real Stockroom image written by the layout-4 writer at d41768f4.
// The WAL was reframed with the current declaration binding and column tags.
// The old answer was 42 and its untagged row cannot be decoded as layout 5.
#[test]
fn a_prior_generation_is_skipped_then_replaced_once() {
    let disk = RamDisk::new();
    let media = RamMedia::new(&disk);
    let image = include_bytes!("selection/layout4.bin");
    let (manifest, rest) = image.split_at(85);
    let (tail, wal) = rest.split_at(128);
    media.atomic_replace("manifest", manifest).unwrap();
    media.atomic_replace("durable_tail", tail).unwrap();
    media
        .atomic_replace("wal/0000000000000001.wal", wal)
        .unwrap();
    let id = EntityRef::<Item>::keyed(SCOPE, b"missing");
    for expected in [1, 0] {
        let home = open(&disk);
        let who = home.governance().find_principal(b"reader").unwrap().0;
        let pin = home.session(who).unwrap().pin().unwrap();
        let save = || home.save::<Codes>(&pin, Wanted::OrSeven(id)).unwrap();
        let (answer, runs) = runs::<_, Codes, _>(&home, &pin, save);
        assert_eq!((answer, runs), (7, expected));
        drop(pin);
        home.close().unwrap();
    }
}

#[test]
fn existence_ignores_every_field_and_a_replacement_identity() {
    let home = open(&RamDisk::new());
    let s = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let id = edit(&s, |d| d.insert(item(1)));
    let read = || asked(&home, &s, Wanted::Exists(id));
    assert_eq!(read(), (1, 1));
    edit(&s, |d| {
        d.set(id, Item::SKU, 2)?;
        d.set(id, Item::TARE_GRAMS, 3)
    });
    assert_eq!(read(), (1, 0));
    edit(&s, |d| d.delete(id));
    assert_eq!(read(), (0, 1));
    assert_ne!(edit(&s, |d| d.insert(item(1))), id);
    assert_eq!(read(), (0, 0));
}

#[derive(WorthProjection)]
#[worth(of = Item)]
struct Code {
    sku: u64,
}

#[test]
fn projections_of_known_and_discovered_rows_track_absence_and_only_their_fields() {
    let home = open(&RamDisk::new());
    let s = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let kit = edit(&s, |d| d.insert(item(1)));
    let missing = EntityRef::<Item>::keyed(SCOPE, b"component");
    let read = || asked(&home, &s, Wanted::Pair(kit, missing));
    assert_eq!(read(), (1, 1));
    edit(&s, |d| d.insert_keyed(b"component", item(2)));
    assert_eq!(read(), (3, 1));
    edit(&s, |d| d.set(missing, Item::TARE_GRAMS, 9));
    assert_eq!(read(), (3, 0));
    edit(&s, |d| d.set(missing, Item::SKU, 5));
    assert_eq!(read(), (6, 1));
}

mod warehouse_probes;
pub(super) use warehouse_probes::selection_trace;

// An independent model of a single replaceable component. Every demand
// compares the warm answer to both the model and a newly built home.
#[derive(Clone, Copy)]
struct Kit {
    sku: u64,
    linked: bool,
    visible: bool,
}

impl Kit {
    fn answer(self) -> u64 {
        if self.linked && self.visible {
            self.sku
        } else {
            0
        }
    }

    fn scratch(self) -> u64 {
        let home = open(&RamDisk::new());
        let s = home.session(principal(&home, "owner", OWNER)).unwrap();
        let reader = principal(&home, "reader", if self.visible { VIEWER } else { &[] });
        let kit = edit(&s, |d| {
            let kit = d.insert(item(1))?;
            let child = d.insert(item(self.sku))?;
            if self.linked {
                d.relate::<KitLine>(kit, child)?;
            }
            Ok(kit)
        });
        demand(&home, &home.session(reader).unwrap(), kit).0
    }
}

fn demand(home: &Home<Stockroom>, s: &Session<Stockroom>, kit: Id) -> (u64, u64) {
    asked(home, s, Wanted::Kit(kit))
}

#[test]
fn seeded_actions_match_a_fresh_home_and_the_kit_model() {
    use crate::suite::fixture::budget;
    use worth_query_host::ExecutionStop;
    let (disk, interrupt) = (RamDisk::new(), Interrupt::default());
    let reopen = || {
        let one = MemoBudget::entries(std::num::NonZeroUsize::MIN);
        interrupted(&disk, config().memo_budget(one), &interrupt)
    };
    let mut home = reopen();
    let writer = principal(&home, "owner", OWNER);
    let reader = principal(&home, "reader", VIEWER);
    let (kit, mut child) = edit(&home.session(writer).unwrap(), |d| {
        Ok((d.insert(item(1))?, d.insert(item(2))?))
    });
    let mut model = Kit {
        sku: 2,
        linked: false,
        visible: true,
    };
    let mut seed = 1548_u64;
    let mut label = String::from("reader");
    for step in 0_u64..400 {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        let s = home.session(writer).unwrap();
        let value = step + 10;
        let op = (seed >> 32) % 10;
        match op {
            0 => {
                edit(&s, |d| d.set(child, Item::SKU, value));
                model.sku = value;
            }
            1 => edit(&s, |d| d.set(child, Item::TARE_GRAMS, value)),
            2 => {
                if model.linked {
                    edit(&s, |d| d.unrelate::<KitLine>(kit, child));
                } else {
                    edit(&s, |d| d.relate::<KitLine>(kit, child));
                }
                model.linked = !model.linked;
            }
            3 => {
                child = edit(&s, |d| {
                    if model.linked {
                        d.unrelate::<KitLine>(kit, child)?;
                    }
                    d.delete(child)?;
                    d.insert(item(value))
                });
                model.linked = false;
                model.sku = value;
            }
            4 => {
                let g = home.governance();
                if model.visible {
                    g.revoke(GrantTarget::Scope(SCOPE), g.grant_id(label.as_bytes()))
                        .unwrap();
                } else {
                    label = format!("again-{step}");
                    grant(&home, (&label, reader), VIEWER, GrantTarget::Scope(SCOPE));
                }
                model.visible = !model.visible;
            }
            5 => {
                asked(&home, &s, Wanted::Exists(kit));
            }
            6 => {
                let cancel = CancellationSource::new();
                let job = s
                    .compute_job(budget(1000, 1 << 20), cancel.token())
                    .unwrap();
                *interrupt.lock().unwrap() = Some(cancel);
                let stopped = job.run(|ctx| {
                    ctx.ask::<Codes>(&Wanted::Interrupted(child, step))
                        .map(drop)
                });
                assert_eq!(
                    stopped.unwrap_err().interruption(),
                    Some(Stop::Execution(ExecutionStop::Cancelled))
                );
            }
            7 => {
                let branch = s.branches().create(&format!("fork-{step}")).unwrap();
                s.branches().switch(branch).unwrap();
                edit(&s, |d| d.set(child, Item::SKU, value));
                s.branches().switch(MAIN).unwrap();
                s.branches().merge_branch(branch, None, None).unwrap();
                model.sku = value;
            }
            8 => {
                edit(&s, |d| d.set(child, Item::SKU, value));
                s.history().undo(&s.branch_head().unwrap()).unwrap();
                assert_eq!(
                    demand(&home, &home.session(reader).unwrap(), kit).0,
                    model.answer()
                );
                s.history().redo(&s.branch_head().unwrap()).unwrap();
                model.sku = value;
            }
            _ => {
                drop(s);
                home.close().unwrap();
                drop(home);
                home = reopen();
            }
        }
        let session = home.session(reader).unwrap();
        let result = demand(&home, &session, kit);
        assert_eq!(result.0, model.answer(), "step {step} op {op}");
        assert_eq!(result.0, model.scratch(), "step {step} op {op}");
        assert_eq!(demand(&home, &session, kit), (model.answer(), 0));
        if op == 5 {
            assert_eq!(result.1, 1);
        }
    }
}
