//! An order is the disclosure boundary. A wave exists exactly while at
//! least one line shares its carrier and cutoff.
mod conformance;
mod scale;

use super::{config, principal, OWNER};
use worth_query_decl::lowering::WorthProducer;
use worth_query_decl::{
    advanced_naming::WorthNameRole, advanced_naming::WorthNamingScheme, worth_program,
    BranchAuthorization, EntityRef, RebacPolicy, WorthAction, WorthBinaryValue, WorthEntity,
    WorthGroup, WorthKey, WorthProducer,
};
use worth_query_host::{Draft, Error, Home, InstalledAction, NameSelection, ResolvedName, Session};
use worth_query_open::{advanced_naming::NamePlan, RamDisk, RamMedia};

#[derive(WorthEntity)]
#[worth(name = "stock.order")]
pub struct Order {
    pub number: u64,
}

#[derive(WorthEntity)]
#[worth(name="stock.line",disclosed_with=Order)]
pub struct PickLine {
    pub order: EntityRef<Order>,
    pub carrier: u64,
    pub cutoff: u64,
    pub units: u64,
    pub note: u64,
}

#[derive(WorthGroup)]
#[worth(name="stock.pick_wave",groups(PickLine by (PickLine::CARRIER, PickLine::CUTOFF)))]
pub struct Wave;

#[derive(Clone, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(name = "stock.wave_seed_line")]
pub struct WaveSeedLine {
    pub owner_idx: u8,
    pub carrier: u64,
    pub units: u64,
}

#[derive(Clone, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(name = "stock.wave_op")]
#[repr(u8)]
pub enum WaveOp {
    InsertOrder {
        number: u64,
    } = 1,
    InsertLine {
        order: EntityRef<Order>,
        carrier: u64,
        cutoff: u64,
        units: u64,
        note: u64,
    } = 2,
    SetCarrier {
        line: EntityRef<PickLine>,
        carrier: u64,
    } = 3,
    SetNote {
        line: EntityRef<PickLine>,
        note: u64,
    } = 4,
    SetUnits {
        line: EntityRef<PickLine>,
        units: u64,
    } = 5,
    SetOrderNumber {
        order: EntityRef<Order>,
        number: u64,
    } = 6,
    DeleteLine {
        line: EntityRef<PickLine>,
    } = 7,
    SeedOrderAndCarriers {
        number: u64,
        carriers: Vec<u64>,
    } = 8,
    SeedRange {
        count: u64,
    } = 9,
    SeedTwoOrdersAndLines {
        lines: Vec<WaveSeedLine>,
    } = 10,
}

#[derive(Debug, Default, Clone, Eq, PartialEq, Ord, PartialOrd, worth_query_decl::WorthKey)]
#[worth(name="receipt.wave_out",version=1,life=owner)]
pub struct WaveOut {
    pub orders: worth_query_decl::BoundedVec<EntityRef<Order>, 4096>,
    pub lines: worth_query_decl::BoundedVec<EntityRef<PickLine>, 4096>,
}

#[derive(WorthAction)]
#[worth(name = "stock.dispatch", writes(Order, PickLine))]
pub struct Edit {
    pub ops: worth_query_decl::BoundedVec<WaveOp, 4096>,
}

impl<P: worth_query_decl::lowering::ProgramScope> InstalledAction<P> for Edit
where
    P: worth_query_decl::lowering::Declares<worth_query_decl::lowering::Entity, Order>
        + worth_query_decl::lowering::Declares<worth_query_decl::lowering::Entity, PickLine>,
{
    type Made = WaveOut;
    type Refusal = Error;

    fn apply(
        d: &mut Draft<'_, P, Self>,
        input: Self,
        _: &P::Resources,
    ) -> Result<Self::Made, Self::Refusal> {
        let mut out = WaveOut::default();
        for op in input.ops.as_slice().iter().cloned() {
            match op {
                WaveOp::InsertOrder { number } => {
                    out.orders.try_push(d.insert(Order { number })?)?
                }
                WaveOp::InsertLine {
                    order,
                    carrier,
                    cutoff,
                    units,
                    note,
                } => out.lines.try_push(d.insert(PickLine {
                    order,
                    carrier,
                    cutoff,
                    units,
                    note,
                })?)?,
                WaveOp::SetCarrier { line, carrier } => d.set(line, PickLine::CARRIER, carrier)?,
                WaveOp::SetNote { line, note } => d.set(line, PickLine::NOTE, note)?,
                WaveOp::SetUnits { line, units } => d.set(line, PickLine::UNITS, units)?,
                WaveOp::SetOrderNumber { order, number } => d.set(order, Order::NUMBER, number)?,
                WaveOp::DeleteLine { line } => d.delete(line)?,
                WaveOp::SeedOrderAndCarriers { number, carriers } => {
                    let order = d.insert(Order { number })?;
                    out.orders.try_push(order)?;
                    for carrier in carriers {
                        out.lines.try_push(d.insert(line(order, carrier))?)?;
                    }
                }
                WaveOp::SeedRange { count } => {
                    let order = d.insert(Order { number: 1 })?;
                    out.orders.try_push(order)?;
                    for carrier in 0..count {
                        d.insert(line(order, carrier))?;
                    }
                    out.lines.try_push(d.insert(line(order, 1))?)?;
                }
                WaveOp::SeedTwoOrdersAndLines { lines } => {
                    let fresh = [
                        d.insert(Order { number: 1 })?,
                        d.insert(Order { number: 2 })?,
                    ];
                    out.orders.try_extend(fresh)?;
                    for item in lines {
                        out.lines.try_push(d.insert(PickLine {
                            units: item.units,
                            ..line(fresh[item.owner_idx as usize], item.carrier)
                        })?)?;
                    }
                }
            }
        }
        Ok(out)
    }
}

#[derive(WorthProducer)]
#[worth(name="stock.units",subject=Wave,reads(PickLine::UNITS),output=u64)]
pub struct Units;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, WorthKey)]
#[worth(name="stock.ticket_slot",version=1,life=owner)]
pub struct Slot(pub u64);

#[derive(WorthEntity)]
#[worth(name="stock.ticket",disclosed_with=Order,via=order,local_key=Slot)]
pub struct Ticket {
    pub order: EntityRef<Order>,
    pub carrier: u64,
    pub count: u64,
    #[worth(link=Assigned)]
    pub zone: EntityRef<Zone>,
}

#[derive(WorthEntity)]
#[worth(name="stock.zone",disclosed_with=Order,via=order,local_key=Slot)]
pub struct Zone {
    pub order: EntityRef<Order>,
    pub carrier: u64,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name="stock.assigned",from=Ticket,to=Zone,max_out=1,on_delete=block)]
pub struct Assigned;

#[derive(WorthEntity)]
#[worth(name="stock.badge",disclosed_with=Order,via=order,local_key=Slot)]
pub struct Badge {
    pub order: EntityRef<Order>,
    pub count: u64,
    pub previous: u64,
}

#[worth_query_decl::listing(name="stock.badges",from=Badge,public,order_by(count))]
pub struct Badges;

#[derive(WorthEntity)]
#[worth(name = "stock.receipt")]
pub struct Receipt {
    #[worth(link=Printed)]
    pub badge: EntityRef<Badge>,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name="stock.printed",from=Receipt,to=Badge,max_out=1,on_delete=block)]
pub struct Printed;

#[worth_query_host::action(name = "stock.print", writes(Receipt, Printed))]
pub fn print(
    d: &mut Draft<'_, Dispatch, Print>,
    badge: EntityRef<Badge>,
) -> Result<EntityRef<Receipt>, Error> {
    d.insert(Receipt { badge })
}

#[derive(WorthGroup)]
#[worth(name="stock.by_zone",groups(Ticket by (Ticket::ZONE)))]
pub struct ByZone;
#[derive(WorthProducer)]
#[worth(name="stock.in_zone",subject=ByZone,reads(Ticket::COUNT),departing(Badge::COUNT),emits(Badge),output=u64)]
pub struct InZone;

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthNameRole)]
#[worth(name = "stock.role")]
#[repr(u16)]
pub enum Role {
    Copy = 1,
}

#[derive(WorthNamingScheme)]
#[worth(name="stock.ticket_names",entity=Ticket,role=Role)]
pub struct Names;

#[derive(WorthProducer)]
#[worth(name="stock.issue",subject=Wave,emits(Ticket,Zone),output=u64)]
pub struct Issue;

#[worth_query_decl::listing(name="stock.tickets",from=Ticket,public,order_by(carrier))]
pub struct Tickets;

#[derive(WorthGroup)]
#[worth(name="stock.ticket_wave",groups(Ticket by (Ticket::COUNT)))]
pub struct Loads;

#[derive(WorthProducer)]
#[worth(name="stock.loads",subject=Loads,output=u64)]
pub struct Count;

#[derive(WorthEntity)]
#[worth(name="stock.manifest",disclosed_with=Order,via=order,emitted_key=Slot)]
pub struct Manifest {
    pub order: EntityRef<Order>,
    pub size: u64,
    pub total: u64,
    pub previous: u64,
    #[worth(link=Paired)]
    pub paired: EntityRef<Manifest>,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name="stock.paired",from=Manifest,to=Manifest,max_out=1,on_delete=block)]
pub struct Paired;

#[derive(WorthProducer)]
#[worth(name="stock.publish",subject=Loads,output=u64,emits(Manifest),
    reads(Order::NUMBER,Ticket::CARRIER),departing(Manifest::TOTAL))]
pub struct Publish;

#[worth_query_decl::listing(name="stock.manifests",from=Manifest,public,order_by(size))]
pub struct Manifests;

worth_program! {
    pub struct Dispatch;
    name:"stock.dispatching",


    declare: [Order,PickLine,Ticket,Zone,Badge,Receipt,Manifest, Units,Issue,Count,InZone,Publish, Edit,Print, Names, Tickets,Badges,Manifests, Assigned,Printed,Paired],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

fn open(disk: &RamDisk) -> Home<Dispatch> {
    worth_query_open::HomeBuilder::<Dispatch>::new(RamMedia::new(disk), config())
        .bind_producer::<Units>(|reads, wave| {
            let members = reads.members(&wave)?;
            assert!(members.windows(2).all(|w| w[0] < w[1]));
            members.into_iter().try_fold(0, |sum, id| {
                Ok(sum + reads.read_field(id, PickLine::UNITS)?)
            })
        })
        .bind_row_producer::<Issue>(|reads, wave, rows| {
            let count = reads.members(&wave)?.len() as u64;
            let carrier = wave.key().0;
            let zone = rows.put(Slot(0), NewZone { carrier })?;
            let ticket = rows.put(
                Slot(0),
                NewTicket {
                    carrier,
                    count,
                    zone: zone.into(),
                },
            )?;
            rows.name(ticket, NamePlan::birth::<Names>(&Slot(carrier)))?;
            Ok(count)
        })
        .bind_row_producer::<InZone>(|r, g, rows| {
            let count = r.members(&g)?.into_iter().try_fold(0, |sum, id| {
                r.read_field(id, Ticket::COUNT).map(|count| sum + count)
            })?;
            let previous = r
                .departing::<Badge>()?
                .first()
                .map(|prior| prior.field(Badge::COUNT))
                .transpose()?
                .unwrap_or(0);
            rows.put(Slot(0), NewBadge { count, previous })?;
            Ok(count)
        })
        .bind_row_producer::<Publish>(|r, group, rows| {
            let size = group.key().0;
            let total = r.members(&group)?.into_iter().try_fold(0, |sum, id| {
                r.read_field(id, Ticket::CARRIER).map(|value| sum + value)
            })?;
            let previous = match r.departing::<Manifest>()?.as_slice() {
                [] => 0,
                [prior] => {
                    assert_eq!(prior.key(), &Slot(size));
                    prior.field(Manifest::TOTAL)?
                }
                _ => panic!("another subject's image"),
            };
            let other = if r.read_field(group.owner(), Order::NUMBER)? == 2 {
                3 - size
            } else {
                size
            };
            let paired = rows.target::<Manifest>(Slot(other))?.into();
            rows.put(
                Slot(size),
                NewManifest {
                    size,
                    total,
                    previous,
                    paired,
                },
            )?;
            Ok(total)
        })
        .bind_producer::<Count>(|r, g| Ok(r.members(&g)?.len() as u64))
        .open()
        .unwrap()
        .0
}

type Store = Session<Dispatch>;
type Owner = EntityRef<Order>;
fn edit(s: &Store, ops: Vec<WaveOp>) -> WaveOut {
    s.act(Edit {
        ops: worth_query_decl::BoundedVec::new(ops).unwrap(),
    })
    .unwrap()
}
fn insert_line_op(order: Owner, carrier: u64) -> WaveOp {
    WaveOp::InsertLine {
        order,
        carrier,
        cutoff: 8,
        units: 1,
        note: 0,
    }
}
fn line(order: Owner, carrier: u64) -> PickLine {
    PickLine {
        order,
        carrier,
        cutoff: 8,
        units: 1,
        note: 0,
    }
}
fn units(s: &Store, order: Owner, carrier: u64) -> Option<u64> {
    s.pin()
        .unwrap()
        .output::<Units>(&worth_query_decl::lowering::GroupRef::<Wave>::new(
            order,
            (carrier, 8),
        ))
        .unwrap()
}
fn world(disk: &RamDisk) -> (Home<Dispatch>, Store) {
    let home = open(disk);
    let s = home.session(principal(&home, "picker", OWNER)).unwrap();
    (home, s)
}

#[test]
fn moves_wake_only_two_waves_and_leaf_edits_do_no_index_work() {
    let (home, s) = world(&RamDisk::new());
    let seeded = edit(
        &s,
        vec![WaveOp::SeedOrderAndCarriers {
            number: 1,
            carriers: vec![1, 2, 3, 1],
        }],
    );
    let (order, id) = (seeded.orders[0], seeded.lines[3]);
    let stats = || {
        worth_query_ops::OpsHome::new(&home)
            .diagnostics()
            .settlement_stats::<Units>(None)
            .unwrap()
    };
    let before = stats();
    edit(
        &s,
        vec![WaveOp::SetCarrier {
            line: id,
            carrier: 2,
        }],
    );
    let work = stats().since(before).unwrap();
    assert_eq!(
        (work.settlement.executions, work.settlement.group_key_visits),
        (2, 2)
    );
    assert_eq!(
        [1, 2, 3].map(|c| units(&s, order, c)),
        [Some(1), Some(2), Some(1)]
    );
    let before = stats();
    edit(&s, vec![WaveOp::SetNote { line: id, note: 9 }]);
    assert_eq!(stats(), before);
    edit(&s, vec![WaveOp::SetUnits { line: id, units: 5 }]);
    let work = stats().since(before).unwrap();
    assert_eq!(
        (work.settlement.executions, work.settlement.group_key_visits),
        (1, 0)
    );
    assert_eq!(units(&s, order, 2), Some(6));
}

#[test]
fn swap_keeps_ticket_and_last_withdrawal_retires_name() {
    let disk = RamDisk::new();
    let (_home, s) = world(&disk);
    let seeded = edit(
        &s,
        vec![WaveOp::SeedOrderAndCarriers {
            number: 1,
            carriers: vec![1, 3],
        }],
    );
    let (order, a, c) = (seeded.orders[0], seeded.lines[0], seeded.lines[1]);
    let old = s.pin().unwrap();
    let ticket = old.query(Tickets).unwrap().rows()[0].id().unwrap();
    let name = old.name_of(ticket.id()).unwrap().unwrap();
    edit(
        &s,
        vec![
            WaveOp::DeleteLine { line: a },
            insert_line_op(order, 2),
            WaveOp::SetCarrier {
                line: c,
                carrier: 1,
            },
        ],
    );
    assert_eq!(s.pin().unwrap().row(ticket).unwrap().carrier, 1);
    assert_eq!(
        s.pin()
            .unwrap()
            .output::<Count>(&worth_query_decl::lowering::GroupRef::<Loads>::new(
                order,
                (1,)
            ))
            .unwrap(),
        Some(2)
    );
    edit(&s, vec![WaveOp::DeleteLine { line: c }]);
    let head = s.pin().unwrap();
    assert_eq!(
        head.output::<Units>(&worth_query_decl::lowering::GroupRef::<Wave>::new(
            order,
            (1, 8)
        ))
        .unwrap(),
        None
    );
    assert!(head.get_row(ticket).unwrap().is_none());
    assert!(matches!(
        head.resolve_name(name, NameSelection::Exact).unwrap(),
        ResolvedName::Retired { .. }
    ));
    assert_eq!(old.row(ticket).unwrap().carrier, 1);
    assert_eq!(
        head.output::<Count>(&worth_query_decl::lowering::GroupRef::<Loads>::new(
            order,
            (1,)
        ))
        .unwrap(),
        Some(1)
    );
}

fn zone(s: &Store, carrier: u64) -> Option<EntityRef<Zone>> {
    let pin = s.pin().unwrap();
    pin.query(Tickets)
        .unwrap()
        .rows()
        .iter()
        .map(|row| pin.row(row.id().unwrap()).unwrap())
        .find(|row| row.carrier == carrier)
        .map(|t| t.zone)
}

mod membership;
