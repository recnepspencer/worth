use crate::suite::fixture::{config, grant, principal, TextKey, EDITOR, OWNER, SCOPE, VIEWER};
use crate::suite::one_job::{runs, AskOnce, SaveOnce};
use std::sync::{Arc, Mutex};
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityId, EntityRef, RebacPolicy, SpatialBox,
    WorthBinaryValue, WorthEntity, WorthProjection,
};
use worth_query_host::{Draft, Error, GrantTarget, Home, Session, SnapshotRead, MAIN};
use worth_query_open::{HomeConfig, Media, MemoBudget, RamDisk, RamMedia};
use worth_query_ops::CancellationSource;
use worth_query_ops::OpsReadExt;

#[derive(WorthEntity)]
#[worth(name = "stock.item", keyed = TextKey)]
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

#[derive(Clone, Debug, Eq, PartialEq, worth_query_decl::WorthBinaryValue)]
#[worth(name = "stock.sel_op")]
#[repr(u8)]
pub enum StockOp {
    InsertItem {
        sku: u64,
    } = 1,
    InsertItemKeyed {
        key: worth_query_decl::BoundedString<64>,
        sku: u64,
    } = 2,
    SetSku {
        item: Id,
        sku: u64,
    } = 3,
    SetTare {
        item: Id,
        tare: u64,
    } = 4,
    DeleteItem {
        item: Id,
    } = 5,
    RelateKitLine {
        from: Id,
        to: Id,
    } = 6,
    UnrelateKitLine {
        from: Id,
        to: Id,
    } = 7,
    SeedKitTwo = 8,
    SeedKitPair {
        child_sku: u64,
        linked: bool,
    } = 9,
}

pub type Edit = EditStockroom;
#[worth_query_host::action(name = "stock.edit", writes(Item, KitLine))]
pub fn edit_stockroom(
    d: &mut Draft<'_, Stockroom, Edit>,
    ops: worth_query_decl::BoundedVec<StockOp, 4096>,
) -> Result<worth_query_decl::BoundedVec<Id, 65536>, Error> {
    let mut out = Vec::new();
    for op in ops.as_slice().iter().cloned() {
        match op {
            StockOp::InsertItem { sku } => out.push(d.insert(item(sku))?),
            StockOp::InsertItemKeyed { key, sku } => {
                out.push(d.insert_keyed(&TextKey::new(key.as_str()), item(sku))?);
            }
            StockOp::SetSku { item, sku } => d.set(item, Item::SKU, sku)?,
            StockOp::SetTare { item, tare } => d.set(item, Item::TARE_GRAMS, tare)?,
            StockOp::DeleteItem { item } => d.delete(item)?,
            StockOp::RelateKitLine { from, to } => d.relate::<KitLine>(from, to)?,
            StockOp::UnrelateKitLine { from, to } => d.unrelate::<KitLine>(from, to)?,
            StockOp::SeedKitTwo => {
                let kit = d.insert(item(1))?;
                let a = d.insert(item(2))?;
                let b = d.insert(item(3))?;
                d.relate::<KitLine>(kit, a)?;
                d.relate::<KitLine>(kit, b)?;
                out.extend([kit, a, b]);
            }
            StockOp::SeedKitPair { child_sku, linked } => {
                let kit = d.insert(item(1))?;
                let child = d.insert(item(child_sku))?;
                if linked {
                    d.relate::<KitLine>(kit, child)?;
                }
                out.extend([kit, child]);
            }
        }
    }
    Ok(worth_query_decl::BoundedVec::new(out)?)
}

worth_program! {
    pub struct Stockroom;
    name: "stockroom",

    declare: [Item, Edit, Codes, KitLine],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn open(disk: &RamDisk) -> Home<Stockroom> {
    interrupted(disk, config(), &Interrupt::default())
}

/// What interrupts the request of a [`Wanted::Interrupted`].
type Interrupt = Arc<Mutex<Option<CancellationSource>>>;

fn interrupted(disk: &RamDisk, config: HomeConfig, interrupt: &Interrupt) -> Home<Stockroom> {
    let interrupt = interrupt.clone();
    let home = worth_query_open::HomeBuilder::<Stockroom>::new(RamMedia::new(disk), config);
    let home = home.bind_recipe::<Codes>(move |r, wanted| {
        Ok(match *wanted {
            Wanted::Kit(kit) => {
                let mut sum = 0;
                for id in r.neighbor_ids::<KitLine>(kit, 10)? {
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

fn edit(s: &Session<Stockroom>, ops: Vec<StockOp>) -> Vec<Id> {
    s.act(Edit {
        ops: worth_query_decl::BoundedVec::new(ops).unwrap(),
    })
    .unwrap()
    .to_vec()
}

fn item(sku: u64) -> Item {
    Item { sku, tare_grams: 0 }
}

#[test]
fn discovered_components_depend_on_membership_and_only_the_field_read() {
    let home = open(&RamDisk::new());
    let s = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let seeded = edit(&s, vec![StockOp::SeedKitTwo]);
    let (kit, a, b) = (seeded[0], seeded[1], seeded[2]);
    let read = || asked(&home, &s, Wanted::Kit(kit));
    assert_eq!(read(), (5, 1));
    for weight in 1..=50 {
        edit(
            &s,
            vec![StockOp::SetTare {
                item: a,
                tare: weight,
            }],
        );
        assert_eq!(read(), (5, 0));
    }
    edit(&s, vec![StockOp::SetSku { item: kit, sku: 11 }]);
    assert_eq!(read(), (5, 0));
    edit(&s, vec![StockOp::UnrelateKitLine { from: kit, to: b }]);
    assert_eq!(read(), (2, 1));
    edit(&s, vec![StockOp::SetSku { item: a, sku: 8 }]);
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
    let id = EntityRef::<Item>::keyed(SCOPE, &TextKey::new("missing")).unwrap();
    for expected in [1, 0] {
        let home = open(&disk);
        let who = worth_query_ops::OpsHome::new(&home)
            .governance()
            .find_principal(b"reader")
            .unwrap()
            .0;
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
    let id = edit(&s, vec![StockOp::InsertItem { sku: 1 }])[0];
    let read = || asked(&home, &s, Wanted::Exists(id));
    assert_eq!(read(), (1, 1));
    edit(
        &s,
        vec![
            StockOp::SetSku { item: id, sku: 2 },
            StockOp::SetTare { item: id, tare: 3 },
        ],
    );
    assert_eq!(read(), (1, 0));
    edit(&s, vec![StockOp::DeleteItem { item: id }]);
    assert_eq!(read(), (0, 1));
    assert_ne!(edit(&s, vec![StockOp::InsertItem { sku: 1 }])[0], id);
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
    let kit = edit(&s, vec![StockOp::InsertItem { sku: 1 }])[0];
    let missing = EntityRef::<Item>::keyed(SCOPE, &TextKey::new("component")).unwrap();
    let read = || asked(&home, &s, Wanted::Pair(kit, missing));
    assert_eq!(read(), (1, 1));
    edit(
        &s,
        vec![StockOp::InsertItemKeyed {
            key: worth_query_decl::BoundedString::new("component").unwrap(),
            sku: 2,
        }],
    );
    assert_eq!(read(), (3, 1));
    edit(
        &s,
        vec![StockOp::SetTare {
            item: missing,
            tare: 9,
        }],
    );
    assert_eq!(read(), (3, 0));
    edit(
        &s,
        vec![StockOp::SetSku {
            item: missing,
            sku: 5,
        }],
    );
    assert_eq!(read(), (6, 1));
}

pub(super) use warehouse::selection_trace;
mod model;
mod warehouse;
