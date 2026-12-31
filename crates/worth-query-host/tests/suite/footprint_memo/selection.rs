use crate::suite::fixture::{config, grant, principal, EDITOR, OWNER, SCOPE, VIEWER};
use crate::suite::one_job::{runs, AskOnce, SaveOnce};
use std::sync::{Arc, Mutex};
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityId, EntityRef, IndexProbe, RebacPolicy, SpatialBox,
    WorthAction, WorthBinaryValue, WorthMultikeyIndex, WorthProducer, WorthProjection,
    WorthQuestion, WorthSchema,
};
use worth_query_host::Stop;
use worth_query_host::{
    Acted, CancellationSource, Draft, Error, GrantTarget, Home, HomeConfig, Media, MemoBudget,
    RamDisk, RamMedia, Run, Session, SnapshotRead, MAIN,
};

#[derive(WorthSchema)]
#[worth(entity = "stock.item")]
pub struct Item {
    sku: u64,
    tare_grams: u64,
}

#[derive(WorthSchema)]
#[worth(relation = "stock.kit_line", from = Item, to = Item)]
pub struct KitLine;

type Id = EntityRef<Item>;

/// Which codes are wanted.
#[derive(Clone, Copy, Debug, PartialEq, WorthBinaryValue)]
#[worth(namespace = "stock.wanted")]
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

impl WorthQuestion for Wanted {}

#[derive(WorthProducer)]
#[worth(producer = "stock.codes", evaluation = fresh, question = Wanted, output = u64, memo(Item::SKU), reads(Item::SKU), outgoing(KitLine))]
pub struct Codes;

#[derive(WorthAction)]
#[worth(action = "stock.edit", writes(Item, KitLine))]
pub struct Edit {}

worth_program! {
    pub struct Stockroom;
    name: "stockroom", entities: [Item], relations: [KitLine], actions: [Edit],
    producers: [Codes], authorization: BranchAuthorization::all_from(RebacPolicy::new()),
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

#[derive(WorthSchema)]
#[worth(entity = "stock.bin")]
pub struct Bin {
    #[worth(sensitive)]
    price: u64,
    #[worth(public_projection)]
    quantity: u64,
    #[worth(public_projection)]
    count: u64,
    area: SpatialBox<2>,
}

#[derive(WorthSchema)]
#[worth(relation = "stock.located", from = Item, to = Bin, max_out = 1)]
pub struct Located;

#[derive(WorthMultikeyIndex)]
#[worth(index = "stock.areas", on = Bin, spatial(area))]
pub struct Areas;

/// Which price is wanted.
#[derive(Clone, Copy, Debug, PartialEq, WorthBinaryValue)]
#[worth(namespace = "stock.priced")]
#[repr(u8)]
pub enum Priced {
    /// The bins in the region.
    Region = 1,
    /// A bin's price where it is disclosed, and a hundred for every bin in
    /// the region.
    Trace(EntityRef<Bin>) = 2,
    /// A bin's price where it is disclosed.
    Amount(EntityRef<Bin>) = 3,
    /// The same as a projection, which must be disclosed.
    Projected(EntityRef<Bin>) = 4,
}

impl WorthQuestion for Priced {}

/// An item's quantity and tare, among this many rows.
#[derive(Clone, Copy, Debug, PartialEq, WorthBinaryValue)]
#[worth(namespace = "stock.audited")]
pub struct Audited {
    item: Id,
    among: u64,
}

impl WorthQuestion for Audited {}

#[derive(WorthProducer)]
#[worth(producer="stock.price", evaluation=fresh, question=Priced, output=u64, memo(Bin::PRICE,Bin::AREA), reads(Bin::{PRICE, AREA}))]
pub struct Price;

#[derive(WorthProducer)]
#[worth(producer="stock.qty", subject = Item, output=u64, linked(Located,Bin::QUANTITY), reads(Item::{SKU, TARE_GRAMS}))]
pub struct Qty;

#[derive(WorthProducer)]
#[worth(producer="stock.inventory", subject = Item, output=u64, linked(Located,Bin::COUNT), reads(Item::{SKU, TARE_GRAMS}))]
pub struct Inventory;

#[derive(WorthProducer)]
#[worth(producer="stock.audit", evaluation=fresh, question=Audited, output=u64, reads(Item::{SKU, TARE_GRAMS}))]
pub struct Audit;

#[derive(WorthAction)]
#[worth(action = "stock.update", writes(Item, Bin, Located))]
pub struct Update {}

worth_program! {
    pub struct Warehouse;
    name:"warehouse",entities:[Item,Bin],relations:[Located],indexes:[Areas],
    actions:[Update],producers:[Price,Qty,Inventory,Audit],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

fn warehouse(disk: &RamDisk) -> Home<Warehouse> {
    audited(disk, false)
}

/// Whose audit observes the item before or after the rows it is among.
fn audited(disk: &RamDisk, item_first: bool) -> Home<Warehouse> {
    Home::<Warehouse>::builder(RamMedia::new(disk), config())
        .produce::<Qty>(|r, id| {
            Ok(r.linked_field::<Located, _, _>(id, Bin::QUANTITY)?
                .unwrap_or(0))
        })
        .produce::<Inventory>(|r, id| {
            Ok(r.linked_field::<Located, _, _>(id, Bin::COUNT)?
                .unwrap_or(0))
        })
        .recipe::<Price>(|r, priced| {
            let amount = |id| Ok::<_, Error>(r.field(id, Bin::PRICE)?.present().unwrap_or(0));
            let hits = || Ok::<_, Error>(r.probe_ids::<Areas>(&region())?.len() as u64);
            Ok(match *priced {
                Priced::Region => hits()?,
                Priced::Trace(id) => amount(id)? + 100 * hits()?,
                Priced::Amount(id) => amount(id)?,
                Priced::Projected(id) => r.project::<Amount>(id)?.price,
            })
        })
        .recipe::<Audit>(move |r, asked| {
            let others = || -> Result<(), Error> {
                for slot in 1..=asked.among {
                    let id = EntityId::new(asked.item.id().table(), slot, 77);
                    assert!(!r.exists(EntityRef::<Item>::new(id)?)?);
                }
                Ok(())
            };
            // At 65,537 units the last of them causes overflow. Observe the
            // item's row on either side of that transition.
            if !item_first {
                others()?;
            }
            assert!(r.exists(asked.item)?);
            let qty = r.produced::<Qty, _>(asked.item)?.unwrap();
            let tare = r.row(asked.item)?.tare_grams;
            if item_first {
                others()?;
            }
            Ok(qty + tare)
        })
        .open()
        .unwrap()
        .0
}

fn update<T>(
    s: &Session<Warehouse>,
    f: impl FnMut(&mut Draft<'_, Warehouse, Update>) -> Result<T, Error>,
) -> T {
    s.act::<Update, _>(Run::Fresh, s.principal(), None, f)
        .and_then(Acted::executed)
        .unwrap()
        .0
}

fn area(x: f64) -> SpatialBox<2> {
    SpatialBox::new([x; 2], [x; 2]).unwrap()
}
fn region() -> IndexProbe {
    IndexProbe::overlapping(SpatialBox::new([0.; 2], [1.; 2]).unwrap()).unwrap()
}
fn bin(price: u64) -> Bin {
    Bin {
        price,
        quantity: 1,
        count: 2,
        area: area(8.),
    }
}

#[test]
fn an_empty_probe_tracks_entry_but_no_other_fields_of_a_hit() {
    let home = warehouse(&RamDisk::new());
    let s = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let id = update(&s, |d| d.insert(bin(7)));
    let observe = || {
        let pin = s.pin().unwrap();
        let ask = || pin.once::<Price>(Priced::Region).unwrap();
        runs::<_, Price, _>(&home, &pin, ask)
    };
    assert_eq!(observe(), (0, 1));
    update(&s, |d| d.set(id, Bin::AREA, area(5.)));
    assert_eq!(observe(), (0, 0));
    update(&s, |d| d.set(id, Bin::AREA, area(0.)));
    assert_eq!(observe(), (1, 1));
    update(&s, |d| d.set(id, Bin::PRICE, 9));
    assert_eq!(observe(), (1, 0));
}

pub(super) fn selection_trace(ops: &[u64], reopen: bool) -> Vec<(u64, u64)> {
    let disk = RamDisk::new();
    let mut home = warehouse(&disk);
    let writer = principal(&home, "editor", EDITOR);
    let reader = principal(&home, "reader", VIEWER);
    let id = update(&home.session(writer).unwrap(), |d| d.insert(bin(7)));
    let observe = |home: &Home<Warehouse>| {
        let pin = home.session(reader).unwrap().pin().unwrap();
        let save = || home.save::<Price>(&pin, Priced::Trace(id)).unwrap();
        let (answer, runs) = runs::<_, Price, _>(home, &pin, save);
        (runs, answer)
    };
    assert_eq!(observe(&home), (1, 0));
    let (mut qty, mut price) = (1, 7);
    let mut trace = Vec::new();
    for op in ops {
        if reopen {
            home.close().unwrap();
            drop(home);
            home = warehouse(&disk);
        }
        let s = home.session(writer).unwrap();
        match op {
            1 => {
                qty += 1;
                update(&s, |d| d.set(id, Bin::QUANTITY, qty));
            }
            2 => {
                price += 1;
                update(&s, |d| d.set(id, Bin::PRICE, price));
            }
            3 => update(&s, |d| d.set(id, Bin::AREA, area(0.))),
            4 => grant(&home, ("reveal", reader), EDITOR, GrantTarget::Scope(SCOPE)),
            5 => update(&s, |d| d.set(id, Bin::AREA, area(5.))),
            _ => unreachable!(),
        }
        let result = observe(&home);
        assert_eq!(observe(&home), (0, result.1));
        trace.push(result);
    }
    trace
}

#[derive(WorthProjection)]
#[worth(of = Bin)]
struct Amount {
    price: u64,
}

#[test]
fn withheld_revealed_and_revoked_twins_release_identical_answers_stats_and_refusals() {
    let world = |secret| {
        let home = warehouse(&RamDisk::new());
        let s = home.session(principal(&home, "writer", EDITOR)).unwrap();
        let reader = principal(&home, "reader", VIEWER);
        let id = update(&s, |d| d.insert(bin(secret)));
        let read = |expected, runs| {
            let pin = home.session(reader).unwrap().pin().unwrap();
            let before = home
                .diagnostics()
                .question_stats::<Price>(&pin, None)
                .unwrap();
            let answer = pin.once::<Price>(Priced::Amount(id)).unwrap();
            let stats = home
                .diagnostics()
                .question_stats::<Price>(&pin, None)
                .unwrap()
                .since(before)
                .unwrap();
            assert_eq!((answer, stats.settlement.executions), (expected, runs));
            let projection = pin.once::<Price>(Priced::Projected(id));
            let refusal = match projection {
                Err(Error::Withheld { field }) => Some(field),
                Ok(value) if value == expected => None,
                other => panic!("unexpected disclosure {other:?}"),
            };
            assert_eq!(refusal, (expected == 0).then_some("price"));
            (answer.to_le_bytes(), stats, refusal)
        };
        let mut entries = vec![read(0, 1)];
        update(&s, |d| d.set(id, Bin::PRICE, 7));
        entries.push(read(0, 0));
        grant(&home, ("reveal", reader), EDITOR, GrantTarget::Scope(SCOPE));
        entries.push(read(7, 1));
        home.govern(|tx| {
            tx.revoke(
                GrantTarget::Scope(SCOPE),
                worth_query_host::grant_named(b"reveal"),
            )
        })
        .unwrap();
        // The original restricted variant is reusable after revocation.
        entries.push(read(0, 0));
        update(&s, |d| d.set(id, Bin::PRICE, secret + 1));
        entries.push(read(0, 0));
        entries
    };
    assert_eq!(world(3), world(1000));
}

fn boundary(units: u64, item_first: bool) -> Vec<u8> {
    let disk = RamDisk::new();
    let home = audited(&disk, item_first);
    let writer = principal(&home, "writer", EDITOR);
    let s = home.session(writer).unwrap();
    let (id, at) = update(&s, |d| {
        let id = d.insert(item(1))?;
        let at = d.insert(bin(7))?;
        d.relate::<Located>(id, at)?;
        Ok((id, at))
    });
    let asked = Audited {
        item: id,
        among: units - 2,
    };
    let read = |home: &Home<Warehouse>| {
        let pin = home.session(writer).unwrap().pin().unwrap();
        let save = || home.save::<Audit>(&pin, asked).unwrap();
        let (answer, runs) = runs::<_, Audit, _>(home, &pin, save);
        (runs, answer)
    };
    assert_eq!(read(&home), (1, 1));
    assert_eq!(
        home.diagnostics().reading_stats().read_units,
        if units > 65536 { 2 } else { units as usize }
    );
    let media = RamMedia::new(&disk);
    let wal = media
        .list("wal")
        .unwrap()
        .into_iter()
        .flat_map(|file| disk.contents(&format!("wal/{file}")).unwrap())
        .collect::<Vec<_>>();
    assert!(!wal.is_empty());
    drop(s);
    home.close().unwrap();
    drop(home);
    let home = audited(&disk, item_first);
    assert_eq!(read(&home), (0, 1));
    let s = home.session(writer).unwrap();
    update(&s, |d| d.set(at, Bin::COUNT, 4));
    assert_eq!(s.pin().unwrap().produced::<Inventory>(id).unwrap(), Some(4));
    assert_eq!(read(&home), (0, 1));
    update(&s, |d| d.set(at, Bin::QUANTITY, 5));
    assert_eq!(read(&home), (1, 5));
    update(&s, |d| d.set(id, Item::TARE_GRAMS, 3));
    assert_eq!(read(&home), (1, 8));
    wal
}

#[test]
fn boundary_union_survives_reopen_in_both_orders() {
    for units in [65535, 65536, 65537] {
        assert!(
            boundary(units, false) == boundary(units, true),
            "different persisted bytes at {units}"
        );
    }
}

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
                if model.visible {
                    home.govern(|tx| {
                        tx.revoke(
                            GrantTarget::Scope(SCOPE),
                            worth_query_host::grant_named(label.as_bytes()),
                        )
                    })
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
                s.undo(&s.branch_head().unwrap()).unwrap();
                assert_eq!(
                    demand(&home, &home.session(reader).unwrap(), kit).0,
                    model.answer()
                );
                s.redo(&s.branch_head().unwrap()).unwrap();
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
