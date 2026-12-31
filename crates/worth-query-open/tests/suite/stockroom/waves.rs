//! An order is the disclosure boundary. A wave exists exactly while at
//! least one line shares its carrier and cutoff.
mod conformance;
mod scale;

use super::{config, principal, OWNER};
use worth_query_decl::lowering::WorthProducer;
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, RebacPolicy, WorthAction, WorthEntity,
    WorthGroup, WorthKey, WorthNameRole, WorthNamingScheme, WorthProducer, WorthQuery,
};
use worth_query_host::{
    Acted, Draft, Error, Home, NameSelection, ResolvedName, Run, Session, SnapshotRead,
};
use worth_query_open::{NamePlan, RamDisk, RamMedia};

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

#[derive(WorthAction)]
#[worth(name = "stock.dispatch", writes(Order, PickLine))]
pub struct Edit {}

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

#[derive(WorthQuery)]
#[worth(name="stock.badges",from=Badge,public,order_by(count))]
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

#[derive(WorthAction)]
#[worth(name = "stock.print", writes(Receipt, Printed))]
pub struct Print {}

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

#[derive(WorthQuery)]
#[worth(name="stock.tickets",from=Ticket,public,order_by(carrier))]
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

#[derive(WorthQuery)]
#[worth(name="stock.manifests",from=Manifest,public,order_by(size))]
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
fn edit<T>(s: &Store, mut f: impl FnMut(&mut Draft<'_, Dispatch, Edit>) -> Result<T, Error>) -> T {
    s.act(Run::fresh(s.principal(), Edit {}), |draft, _| f(draft))
        .and_then(Acted::executed)
        .unwrap()
        .0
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
    let (order, id) = edit(&s, |d| {
        let order = d.insert(Order { number: 1 })?;
        for carrier in 1..=3 {
            d.insert(line(order, carrier))?;
        }
        Ok((order, d.insert(line(order, 1))?))
    });
    let stats = || {
        worth_query_ops::OpsHome::new(&home)
            .diagnostics()
            .settlement_stats::<Units>(None)
            .unwrap()
    };
    let before = stats();
    edit(&s, |d| d.set(id, PickLine::CARRIER, 2));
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
    edit(&s, |d| d.set(id, PickLine::NOTE, 9));
    assert_eq!(stats(), before);
    edit(&s, |d| d.set(id, PickLine::UNITS, 5));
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
    let (order, a, c) = edit(&s, |d| {
        let order = d.insert(Order { number: 1 })?;
        Ok((order, d.insert(line(order, 1))?, d.insert(line(order, 3))?))
    });
    let old = s.pin().unwrap();
    let ticket = old.query(Tickets).unwrap().rows()[0].id().unwrap();
    let name = old.name_of(ticket.id()).unwrap().unwrap();
    edit(&s, |d| {
        d.delete(a)?;
        d.insert(line(order, 2))?;
        d.set(c, PickLine::CARRIER, 1)
    });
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
    edit(&s, |d| d.delete(c));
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
