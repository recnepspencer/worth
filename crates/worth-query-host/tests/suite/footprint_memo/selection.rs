use crate::suite::fixture::{config, grant, principal, EDITOR, OWNER, SCOPE, VIEWER};
use crate::suite::one_job::{DemandOnce, PersistOnce};
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, RebacPolicy, SpatialBox, WorthAction,
    WorthMultikeyIndex, WorthProducer, WorthProjection, WorthQuery, WorthSchema,
};
use worth_query_host::{
    Acted, Draft, EntityId, Error, GrantTarget, Home, IndexProbe, Media, MemoBudget, RamDisk,
    RamMedia, Reading, Run, Session, Stop, MAIN,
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

#[derive(WorthProducer)]
#[worth(producer = "stock.codes", evaluation = fresh, output = u64, memo(Item::SKU), reads(Item::SKU), outgoing(KitLine))]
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
    Home::open(RamMedia::new(disk), config()).unwrap().0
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
    let read = || {
        let pin = s.pin().unwrap();
        let seeds = [kit.id()];
        let key = Reading::for_rows(b"kit", &seeds).with_dynamic_reads();
        let before = home.reading_stats::<Codes>(&pin, None).unwrap();
        let result = pin
            .ask_once::<Codes>(key, |r, _| {
                let mut sum = 0;
                for id in r.neighbors_dynamic::<KitLine>(kit, 10)? {
                    sum += r.field(id, Item::SKU)?.present().unwrap();
                }
                Ok(sum)
            })
            .unwrap();
        (
            result,
            home.reading_stats::<Codes>(&pin, None)
                .unwrap()
                .since(before)
                .unwrap()
                .executions,
        )
    };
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
        let mut runs = 0;
        let answer = home
            .save::<Codes>(&pin, Reading::for_rows(b"old", &[id.id()]), |r, _| {
                runs += 1;
                Ok(r.field(id, Item::SKU)?.present().unwrap_or(7))
            })
            .unwrap();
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
    let read = || {
        let mut runs = 0;
        let answer = s
            .pin()
            .unwrap()
            .ask_once::<Codes>(Reading::for_rows(b"exists", &[id.id()]), |r, _| {
                runs += 1;
                Ok(u64::from(r.exists(id)?))
            })
            .unwrap();
        (runs, answer)
    };
    assert_eq!(read(), (1, 1));
    edit(&s, |d| {
        d.set(id, Item::SKU, 2)?;
        d.set(id, Item::TARE_GRAMS, 3)
    });
    assert_eq!(read(), (0, 1));
    edit(&s, |d| d.delete(id));
    assert_eq!(read(), (1, 0));
    assert_ne!(edit(&s, |d| d.insert(item(1))), id);
    assert_eq!(read(), (0, 0));
}

#[derive(WorthProjection)]
#[worth(of = Item)]
struct Code {
    sku: u64,
}

#[derive(WorthProjection)]
#[worth(of = Item)]
struct Weight {
    tare_grams: u64,
}

#[test]
fn seeded_and_discovered_projections_track_absence_and_enforce_the_field_ceiling() {
    let home = open(&RamDisk::new());
    let s = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let kit = edit(&s, |d| d.insert(item(1)));
    let missing = EntityRef::<Item>::keyed(SCOPE, b"component");
    let read = || {
        let mut runs = 0;
        let answer = s
            .pin()
            .unwrap()
            .ask_once::<Codes>(
                Reading::for_rows(b"project", &[kit.id()]).with_dynamic_reads(),
                |r, _| {
                    runs += 1;
                    assert!(matches!(
                        r.field(kit, Item::TARE_GRAMS),
                        Err(Error::OutsideFootprint { .. })
                    ));
                    assert!(matches!(
                        r.project::<Weight>(missing).map(|p| p.tare_grams),
                        Err(Error::OutsideFootprint { .. })
                    ));
                    assert!(matches!(
                        r.project_many::<Weight>(&[]),
                        Err(Error::OutsideFootprint { .. })
                    ));
                    let seed = r.project::<Code>(kit)?.sku;
                    let mut result = seed;
                    for (id, code) in r.project_many::<Code>(&[missing])? {
                        assert_eq!(code.sku, r.project::<Code>(id)?.sku);
                        result += code.sku;
                    }
                    Ok(result)
                },
            )
            .unwrap();
        (runs, answer)
    };
    assert_eq!(read(), (1, 1));
    edit(&s, |d| d.insert_keyed(b"component", item(2)));
    assert_eq!(read(), (1, 3));
    edit(&s, |d| d.set(missing, Item::TARE_GRAMS, 9));
    assert_eq!(read(), (0, 3));
    edit(&s, |d| d.set(missing, Item::SKU, 5));
    assert_eq!(read(), (1, 6));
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

#[derive(WorthQuery)]
#[worth(query = "stock.filtered", from = Bin, public, order_by(price), select(price))]
pub struct Filtered {
    #[worth(on = quantity, cmp = "<=")]
    ceiling: u64,
}

#[derive(WorthQuery)]
#[worth(query = "stock.ordered", from = Bin, public, order_by(quantity), select(price))]
pub struct Ordered {}

#[derive(WorthQuery)]
#[worth(query = "stock.projected", from = Bin, public, order_by(price), select(quantity))]
pub struct Projected {}

#[derive(WorthProducer)]
#[worth(producer="stock.price", evaluation=fresh, output=u64, memo(Bin::PRICE,Bin::AREA), reads(Bin::{PRICE, AREA}))]
pub struct Price;

#[derive(WorthProducer)]
#[worth(producer="stock.qty", subject = Item, output=u64, linked(Located,Bin::QUANTITY), reads(Item::{SKU, TARE_GRAMS}))]
pub struct Qty;

#[derive(WorthProducer)]
#[worth(producer="stock.inventory", subject = Item, output=u64, linked(Located,Bin::COUNT), reads(Item::{SKU, TARE_GRAMS}))]
pub struct Inventory;

#[derive(WorthProducer)]
#[worth(producer="stock.audit", evaluation=fresh, output=u64, reads(Item::{SKU, TARE_GRAMS}))]
pub struct Audit;

#[derive(WorthAction)]
#[worth(action = "stock.update", writes(Item, Bin, Located))]
pub struct Update {}

worth_program! {
    pub struct Warehouse;
    name:"warehouse",entities:[Item,Bin],relations:[Located],indexes:[Areas],
    queries:[Filtered,Ordered,Projected],actions:[Update],producers:[Price,Qty,Inventory,Audit],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

fn warehouse(disk: &RamDisk) -> Home<Warehouse> {
    Home::<Warehouse>::builder(RamMedia::new(disk), config())
        .produce::<Qty>(|r, id| {
            Ok(r.linked_field::<Located, _, _>(id, Bin::QUANTITY)?
                .unwrap_or(0))
        })
        .produce::<Inventory>(|r, id| {
            Ok(r.linked_field::<Located, _, _>(id, Bin::COUNT)?
                .unwrap_or(0))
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
fn filters_order_and_projection_each_require_permission_even_on_empty_tables() {
    let home = warehouse(&RamDisk::new());
    let s = home.session(principal(&home, "editor", EDITOR)).unwrap();
    s.pin()
        .unwrap()
        .ask_once::<Price>(Reading::for_rows(b"queries", &[]).with_queries(), |r, _| {
            assert!(matches!(
                r.query(Filtered { ceiling: 2 }),
                Err(Error::OutsideFootprint { .. })
            ));
            assert!(matches!(
                r.query(Ordered {}),
                Err(Error::OutsideFootprint { .. })
            ));
            assert!(matches!(
                r.query(Projected {}),
                Err(Error::OutsideFootprint { .. })
            ));
            Ok(0)
        })
        .unwrap();
}

#[test]
fn an_empty_probe_tracks_entry_but_no_other_fields_of_a_hit() {
    let home = warehouse(&RamDisk::new());
    let s = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let id = update(&s, |d| d.insert(bin(7)));
    let observe = || {
        let mut runs = 0;
        let answer = s
            .pin()
            .unwrap()
            .ask_once::<Price>(Reading::for_rows(b"probe", &[]).with_queries(), |r, _| {
                runs += 1;
                let hits = r.probe_ids::<Areas>(&region())?;
                assert!(hits.is_empty() || hits == [id]);
                Ok(hits.len() as u64)
            })
            .unwrap();
        (runs, answer)
    };
    assert_eq!(observe(), (1, 0));
    update(&s, |d| d.set(id, Bin::AREA, area(5.)));
    assert_eq!(observe(), (0, 0));
    update(&s, |d| d.set(id, Bin::AREA, area(0.)));
    assert_eq!(observe(), (1, 1));
    update(&s, |d| d.set(id, Bin::PRICE, 9));
    assert_eq!(observe(), (0, 1));
}

pub(super) fn selection_trace(ops: &[u64], reopen: bool) -> Vec<(u64, u64)> {
    let disk = RamDisk::new();
    let mut home = warehouse(&disk);
    let writer = principal(&home, "editor", EDITOR);
    let reader = principal(&home, "reader", VIEWER);
    let id = update(&home.session(writer).unwrap(), |d| d.insert(bin(7)));
    let observe = |home: &Home<Warehouse>| {
        let pin = home.session(reader).unwrap().pin().unwrap();
        let mut runs = 0;
        let answer = home
            .save::<Price>(
                &pin,
                Reading::for_rows(b"trace", &[id.id()]).with_queries(),
                |r, _| {
                    runs += 1;
                    Ok(r.field(id, Bin::PRICE)?.present().unwrap_or(0)
                        + 100 * r.probe_ids::<Areas>(&region())?.len() as u64)
                },
            )
            .unwrap();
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
            let before = home.reading_stats::<Price>(&pin, None).unwrap();
            let answer = pin
                .ask_once::<Price>(Reading::for_rows(b"amount", &[id.id()]), |r, _| {
                    Ok(r.field(id, Bin::PRICE)?.present().unwrap_or(0))
                })
                .unwrap();
            let stats = home
                .reading_stats::<Price>(&pin, None)
                .unwrap()
                .since(before)
                .unwrap();
            assert_eq!((answer, stats.executions), (expected, runs));
            let projection = pin
                .ask_once::<Price>(Reading::for_rows(b"projection", &[id.id()]), |r, _| {
                    Ok(r.project::<Amount>(id)?.price)
                });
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
        let g = home.governance();
        g.revoke(GrantTarget::Scope(SCOPE), g.grant_id(b"reveal"))
            .unwrap();
        // The original restricted variant is reusable after revocation.
        entries.push(read(0, 0));
        update(&s, |d| d.set(id, Bin::PRICE, secret + 1));
        entries.push(read(0, 0));
        entries
    };
    assert_eq!(world(3), world(1000));
}

fn boundary(units: u64, whole_first: bool) -> Vec<u8> {
    let disk = RamDisk::new();
    let home = warehouse(&disk);
    let writer = principal(&home, "writer", EDITOR);
    let s = home.session(writer).unwrap();
    let (id, at) = update(&s, |d| {
        let id = d.insert(item(1))?;
        let at = d.insert(bin(7))?;
        d.relate::<Located>(id, at)?;
        Ok((id, at))
    });
    let mut seeds: Vec<_> = (1..units - 1)
        .map(|slot| EntityId::new(id.id().table(), slot, 77))
        .collect();
    seeds.push(id.id());
    if whole_first {
        seeds.reverse();
    }
    let read = |home: &Home<Warehouse>| {
        let pin = home.session(writer).unwrap().pin().unwrap();
        let mut runs = 0;
        let answer = home
            .save::<Audit>(&pin, Reading::for_rows(b"boundary", &seeds), |r, _| {
                runs += 1;
                // At 65,537 units the point output causes overflow. Observe
                // the whole row on either side of that transition.
                let total = if whole_first {
                    let tare = r.row(id)?.tare_grams;
                    let qty = r.produced::<Qty, _>(id)?.unwrap();
                    assert!(r.exists(id)?);
                    tare + qty
                } else {
                    assert!(r.exists(id)?);
                    let qty = r.produced::<Qty, _>(id)?.unwrap();
                    qty + r.row(id)?.tare_grams
                };
                Ok(total)
            })
            .unwrap();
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
    let home = warehouse(&disk);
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
        demand(&home.session(reader).unwrap(), kit).0
    }
}

fn demand(s: &Session<Stockroom>, kit: EntityRef<Item>) -> (u64, usize) {
    let mut runs = 0;
    let answer = s
        .pin()
        .unwrap()
        .ask_once::<Codes>(
            Reading::for_rows(b"one", &[kit.id()]).with_dynamic_reads(),
            |r, _| {
                runs += 1;
                let mut value = 0;
                for id in r.neighbors::<KitLine>(kit, 1)? {
                    value += r.project::<Code>(id)?.sku;
                }
                Ok(value)
            },
        )
        .unwrap();
    (answer, runs)
}

#[test]
fn seeded_actions_match_a_fresh_home_and_the_kit_model() {
    use crate::suite::fixture::budget;
    use worth_query_host::{CancellationSource, ExecutionStop};
    let disk = RamDisk::new();
    let reopen = || {
        Home::<Stockroom>::open(
            RamMedia::new(&disk),
            config().memo_budget(MemoBudget::entries(std::num::NonZeroUsize::MIN)),
        )
        .unwrap()
        .0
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
                s.pin()
                    .unwrap()
                    .ask_once::<Codes>(Reading::for_rows(b"evict", &[kit.id()]), |r, _| {
                        Ok(u64::from(r.exists(kit)?))
                    })
                    .unwrap();
            }
            6 => {
                let cancel = CancellationSource::new();
                let job = s
                    .compute_job(budget(1000, 1 << 20), cancel.token())
                    .unwrap();
                let stopped = job.run(|ctx| {
                    Ok(ctx.produce::<Codes>(
                        Reading::for_rows(&step.to_le_bytes(), &[child.id()]),
                        |r, _| {
                            let answer = r.project::<Code>(child)?.sku;
                            cancel.cancel();
                            Ok(answer)
                        },
                    )?)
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
                    demand(&home.session(reader).unwrap(), kit).0,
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
        let result = demand(&session, kit);
        assert_eq!(result.0, model.answer(), "step {step} op {op}");
        assert_eq!(result.0, model.scratch(), "step {step} op {op}");
        assert_eq!(demand(&session, kit), (model.answer(), 0));
        if op == 5 {
            assert_eq!(result.1, 1);
        }
    }
}
