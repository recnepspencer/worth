use super::*;
use worth_query_decl::lowering::WorthQuestion;
use worth_query_decl::{WorthRecipe, WorthRelation};
use worth_query_ops::OpsReadExt;

#[derive(WorthEntity)]
#[worth(name = "stock.bin")]
pub struct Bin {
    #[worth(sensitive)]
    price: u64,
    #[worth(public_projection)]
    quantity: u64,
    #[worth(public_projection)]
    count: u64,
    area: SpatialBox<2>,
}

#[derive(WorthRelation)]
#[worth(name = "stock.located", from = Item, to = Bin, max_out = 1)]
pub struct Located;

#[derive(worth_query_decl::WorthIndex)]
#[worth(name = "stock.areas", on = Bin, spatial(area))]
pub struct Areas;

/// Which price is wanted.
#[derive(Clone, Copy, Debug, PartialEq, WorthBinaryValue)]
#[worth(name = "stock.priced")]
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
#[worth(name = "stock.audited")]
pub struct Audited {
    item: Id,
    among: u64,
}

impl WorthQuestion for Audited {}

#[derive(WorthRecipe)]
#[worth(name ="stock.price",  question=Priced, output=u64, memo(Bin::PRICE,Bin::AREA), reads(Bin::{PRICE, AREA}), probes(Areas))]
pub struct Price;

#[derive(worth_query_decl::WorthProducer)]
#[worth(name ="stock.qty", subject = Item, output=u64, linked(Located,Bin::QUANTITY), reads(Item::{SKU, TARE_GRAMS}))]
pub struct Qty;

#[derive(worth_query_decl::WorthProducer)]
#[worth(name ="stock.inventory", subject = Item, output=u64, linked(Located,Bin::COUNT), reads(Item::{SKU, TARE_GRAMS}))]
pub struct Inventory;

#[derive(WorthRecipe)]
#[worth(name ="stock.audit",  question=Audited, output=u64, reads(Item::{SKU, TARE_GRAMS}), memo = none)]
pub struct Audit;

#[derive(Clone, Debug, Eq, PartialEq, worth_query_decl::WorthBinaryValue)]
#[worth(name = "stock.warehouse_op")]
#[repr(u8)]
pub enum WarehouseOp {
    InsertBin {
        price: u64,
    } = 1,
    SetBinArea {
        bin: EntityRef<Bin>,
        area: SpatialBox<2>,
    } = 2,
    SetBinPrice {
        bin: EntityRef<Bin>,
        price: u64,
    } = 3,
    SetBinQuantity {
        bin: EntityRef<Bin>,
        quantity: u64,
    } = 4,
    SetBinCount {
        bin: EntityRef<Bin>,
        count: u64,
    } = 5,
    SetItemTare {
        item: Id,
        tare: u64,
    } = 6,
    SeedLocatedItemAndBin = 7,
}

#[derive(Debug, Default, Clone, Eq, PartialEq, Ord, PartialOrd, worth_query_decl::WorthKey)]
#[worth(name="receipt.warehouse_out",version=1,life=owner)]
pub struct WarehouseOut {
    pub items: worth_query_decl::BoundedVec<Id, 4096>,
    pub bins: worth_query_decl::BoundedVec<EntityRef<Bin>, 4096>,
}

pub type Update = UpdateWarehouse;
#[worth_query_host::action(name = "stock.update", writes(Item, Bin, Located))]
pub fn update_warehouse(
    d: &mut Draft<'_, Warehouse, Update>,
    ops: worth_query_decl::BoundedVec<WarehouseOp, 4096>,
) -> Result<WarehouseOut, Error> {
    let mut out = WarehouseOut::default();
    for op in ops.as_slice().iter().cloned() {
        match op {
            WarehouseOp::InsertBin { price } => out.bins.try_push(d.insert(bin(price))?)?,
            WarehouseOp::SetBinArea { bin, area } => d.set(bin, Bin::AREA, area)?,
            WarehouseOp::SetBinPrice { bin, price } => d.set(bin, Bin::PRICE, price)?,
            WarehouseOp::SetBinQuantity { bin, quantity } => d.set(bin, Bin::QUANTITY, quantity)?,
            WarehouseOp::SetBinCount { bin, count } => d.set(bin, Bin::COUNT, count)?,
            WarehouseOp::SetItemTare { item, tare } => d.set(item, Item::TARE_GRAMS, tare)?,
            WarehouseOp::SeedLocatedItemAndBin => {
                let id = d.insert(item(1))?;
                let at = d.insert(bin(7))?;
                d.relate::<Located>(id, at)?;
                out.items.try_push(id)?;
                out.bins.try_push(at)?;
            }
        }
    }
    Ok(out)
}

worth_program! {
    pub struct Warehouse;
    name:"warehouse",


    declare: [Areas, Item,Bin, Qty,Inventory, Update, Price,Audit, Located],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

fn warehouse(disk: &RamDisk) -> Home<Warehouse> {
    audited(disk, false)
}

/// Whose audit observes the item before or after the rows it is among.
fn audited(disk: &RamDisk, item_first: bool) -> Home<Warehouse> {
    worth_query_open::HomeBuilder::<Warehouse>::new(RamMedia::new(disk), config())
        .bind_producer::<Qty>(|r, id| {
            Ok(r.linked_field::<Located, _, _>(id, Bin::QUANTITY)?
                .unwrap_or(0))
        })
        .bind_producer::<Inventory>(|r, id| {
            Ok(r.linked_field::<Located, _, _>(id, Bin::COUNT)?
                .unwrap_or(0))
        })
        .bind_recipe::<Price>(|r, priced| {
            let amount = |id| Ok::<_, Error>(r.field(id, Bin::PRICE)?.present().unwrap_or(0));
            let hits = || Ok::<_, Error>(r.probe_ids::<Areas>(region())?.len() as u64);
            Ok(match *priced {
                Priced::Region => hits()?,
                Priced::Trace(id) => amount(id)? + 100 * hits()?,
                Priced::Amount(id) => amount(id)?,
                Priced::Projected(id) => r.project::<Amount>(id)?.price,
            })
        })
        .bind_recipe::<Audit>(move |r, asked| {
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
            let qty = r.output::<Qty>(asked.item)?.unwrap();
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

fn update(s: &Session<Warehouse>, ops: Vec<WarehouseOp>) -> WarehouseOut {
    s.act(Update {
        ops: worth_query_decl::BoundedVec::new(ops).unwrap(),
    })
    .unwrap()
}

fn area(x: f64) -> SpatialBox<2> {
    SpatialBox::new([x; 2], [x; 2]).unwrap()
}
fn region() -> SpatialBox<2> {
    SpatialBox::new([0.; 2], [1.; 2]).unwrap()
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
    let id = update(&s, vec![WarehouseOp::InsertBin { price: 7 }]).bins[0];
    let observe = || {
        let pin = s.pin().unwrap();
        let ask = || pin.once::<Price>(Priced::Region).unwrap();
        runs::<_, Price, _>(&home, &pin, ask)
    };
    assert_eq!(observe(), (0, 1));
    update(
        &s,
        vec![WarehouseOp::SetBinArea {
            bin: id,
            area: area(5.),
        }],
    );
    assert_eq!(observe(), (0, 0));
    update(
        &s,
        vec![WarehouseOp::SetBinArea {
            bin: id,
            area: area(0.),
        }],
    );
    assert_eq!(observe(), (1, 1));
    update(&s, vec![WarehouseOp::SetBinPrice { bin: id, price: 9 }]);
    assert_eq!(observe(), (1, 0));
}

pub(in super::super) fn selection_trace(ops: &[u64], reopen: bool) -> Vec<(u64, u64)> {
    let disk = RamDisk::new();
    let mut home = warehouse(&disk);
    let writer = principal(&home, "editor", EDITOR);
    let reader = principal(&home, "reader", VIEWER);
    let id = update(
        &home.session(writer).unwrap(),
        vec![WarehouseOp::InsertBin { price: 7 }],
    )
    .bins[0];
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
                update(
                    &s,
                    vec![WarehouseOp::SetBinQuantity {
                        bin: id,
                        quantity: qty,
                    }],
                );
            }
            2 => {
                price += 1;
                update(&s, vec![WarehouseOp::SetBinPrice { bin: id, price }]);
            }
            3 => {
                update(
                    &s,
                    vec![WarehouseOp::SetBinArea {
                        bin: id,
                        area: area(0.),
                    }],
                );
            }
            4 => grant(&home, ("reveal", reader), EDITOR, GrantTarget::Scope(SCOPE)),
            5 => {
                update(
                    &s,
                    vec![WarehouseOp::SetBinArea {
                        bin: id,
                        area: area(5.),
                    }],
                );
            }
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
        let id = update(&s, vec![WarehouseOp::InsertBin { price: secret }]).bins[0];
        let read = |expected, runs| {
            let pin = home.session(reader).unwrap().pin().unwrap();
            let before = worth_query_ops::OpsHome::new(&home)
                .diagnostics()
                .question_stats::<Price>(&pin, None)
                .unwrap();
            let answer = pin.once::<Price>(Priced::Amount(id)).unwrap();
            let stats = worth_query_ops::OpsHome::new(&home)
                .diagnostics()
                .question_stats::<Price>(&pin, None)
                .unwrap()
                .since(before)
                .unwrap();
            assert_eq!((answer, stats.settlement.executions), (expected, runs));
            let projection = pin.once::<Price>(Priced::Projected(id));
            let refusal = match projection {
                Err(ref e) if e.withheld_field().is_some() => e.withheld_field(),
                Ok(value) if value == expected => None,
                other => panic!("unexpected disclosure {other:?}"),
            };
            assert_eq!(refusal, (expected == 0).then_some("price"));
            (answer.to_le_bytes(), stats, refusal)
        };
        let mut entries = vec![read(0, 1)];
        update(&s, vec![WarehouseOp::SetBinPrice { bin: id, price: 7 }]);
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
        update(
            &s,
            vec![WarehouseOp::SetBinPrice {
                bin: id,
                price: secret + 1,
            }],
        );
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
    let seeded = update(&s, vec![WarehouseOp::SeedLocatedItemAndBin]);
    let (id, at) = (seeded.items[0], seeded.bins[0]);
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
        worth_query_ops::OpsHome::new(&home)
            .diagnostics()
            .reading_stats()
            .read_units,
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
    update(&s, vec![WarehouseOp::SetBinCount { bin: at, count: 4 }]);
    assert_eq!(s.pin().unwrap().output::<Inventory>(id).unwrap(), Some(4));
    assert_eq!(read(&home), (0, 1));
    update(
        &s,
        vec![WarehouseOp::SetBinQuantity {
            bin: at,
            quantity: 5,
        }],
    );
    assert_eq!(read(&home), (1, 5));
    update(&s, vec![WarehouseOp::SetItemTare { item: id, tare: 3 }]);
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
