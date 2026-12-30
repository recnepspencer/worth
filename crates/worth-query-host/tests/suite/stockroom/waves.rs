//! An order is the disclosure boundary. A wave exists exactly while at
//! least one line shares its carrier and cutoff.
mod conformance;
mod scale;

use super::{config, principal, OWNER};
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, RebacPolicy, WorthAction, WorthGroup, WorthKey,
    WorthNameRole, WorthNamingScheme, WorthProducer, WorthQuery, WorthSchema,
};
use worth_query_host::{
    Acted, Draft, Error, Home, NamePlan, NameSelection, RamDisk, RamMedia, ResolvedName, Run,
    Session,
};

#[derive(WorthSchema)]
#[worth(entity = "stock.order")]
pub struct Order {
    pub number: u64,
}

#[derive(WorthSchema)]
#[worth(entity="stock.line",disclosed_with=Order)]
pub struct PickLine {
    pub order: EntityRef<Order>,
    pub carrier: u64,
    pub cutoff: u64,
    pub units: u64,
    pub note: u64,
}

#[derive(WorthGroup)]
#[worth(group="stock.pick_wave",groups(PickLine by (PickLine::CARRIER, PickLine::CUTOFF)))]
pub struct Wave;

#[derive(WorthAction)]
#[worth(action = "stock.dispatch", writes(Order, PickLine))]
pub struct Edit {}

#[derive(WorthProducer)]
#[worth(producer="stock.units",evaluation=fresh,required,reads(PickLine),output=u64)]
pub struct Units;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, WorthKey)]
#[worth(key="stock.ticket_slot",version=1,life=owner)]
pub struct Slot(pub u64);

#[derive(WorthSchema)]
#[worth(entity="stock.ticket",disclosed_with=Order,via=order,local_key=Slot)]
pub struct Ticket {
    pub order: EntityRef<Order>,
    pub carrier: u64,
    pub count: u64,
    #[worth(link=Assigned)]
    pub zone: EntityRef<Zone>,
}

#[derive(WorthSchema)]
#[worth(entity="stock.zone",disclosed_with=Order,via=order,local_key=Slot)]
pub struct Zone {
    pub order: EntityRef<Order>,
    pub carrier: u64,
}

#[derive(WorthSchema)]
#[worth(relation="stock.assigned",from=Ticket,to=Zone,max_out=1,on_delete=block)]
pub struct Assigned;

#[derive(WorthSchema)]
#[worth(entity="stock.badge",disclosed_with=Order,via=order,local_key=Slot)]
pub struct Badge {
    pub order: EntityRef<Order>,
    pub count: u64,
    pub previous: u64,
}

#[derive(WorthQuery)]
#[worth(query="stock.badges",from=Badge,public,order_by(count))]
pub struct Badges;

#[derive(WorthSchema)]
#[worth(entity = "stock.receipt")]
pub struct Receipt {
    #[worth(link=Printed)]
    pub badge: EntityRef<Badge>,
}

#[derive(WorthSchema)]
#[worth(relation="stock.printed",from=Receipt,to=Badge,max_out=1,on_delete=block)]
pub struct Printed;

#[derive(WorthAction)]
#[worth(action = "stock.print", writes(Receipt, Printed))]
pub struct Print {}

#[derive(WorthGroup)]
#[worth(group="stock.by_zone",groups(Ticket by (Ticket::ZONE)))]
pub struct ByZone;
#[derive(WorthProducer)]
#[worth(producer="stock.in_zone",evaluation=fresh,required,reads(Ticket),departing,emits(Badge),output=u64)]
pub struct InZone;

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthNameRole)]
#[worth(namespace = "stock.role")]
#[repr(u16)]
pub enum Role {
    Copy = 1,
}

#[derive(WorthNamingScheme)]
#[worth(scheme="stock.ticket_names",entity=Ticket,role=Role)]
pub struct Names;

#[derive(WorthProducer)]
#[worth(producer="stock.issue",evaluation=fresh,required,reads(PickLine),emits(Ticket,Zone),output=u64)]
pub struct Issue;

#[derive(WorthQuery)]
#[worth(query="stock.tickets",from=Ticket,public,order_by(carrier))]
pub struct Tickets;

#[derive(WorthGroup)]
#[worth(group="stock.ticket_wave",groups(Ticket by (Ticket::COUNT)))]
pub struct Loads;

#[derive(WorthProducer)]
#[worth(producer="stock.loads",evaluation=fresh,required,reads(Ticket),output=u64)]
pub struct Count;

worth_program! {
    pub struct Dispatch;
    name:"stock.dispatching", entities:[Order,PickLine,Ticket,Zone,Badge,Receipt],relations:[Assigned,Printed],actions:[Edit,Print],
    producers:[Units,Issue,Count,InZone],queries:[Tickets,Badges],naming:[Names],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

fn open(disk: &RamDisk) -> Home<Dispatch> {
    Home::<Dispatch>::builder(RamMedia::new(disk), config())
        .produce::<Units, Wave>(|reads, wave| {
            let members = reads.members(&wave)?;
            assert!(members.windows(2).all(|w| w[0] < w[1]));
            members
                .into_iter()
                .try_fold(0, |sum, id| Ok(sum + reads.field(id, PickLine::UNITS)?))
        })
        .produce_rows::<Issue, Wave>(|reads, wave, rows| {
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
        .produce_rows::<InZone, ByZone>(|r, g, rows| {
            let count = r.members(&g)?.into_iter().try_fold(0, |sum, id| {
                r.field(id, Ticket::COUNT).map(|count| sum + count)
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
        .produce::<Count, Loads>(|r, g| Ok(r.members(&g)?.len() as u64))
        .open()
        .unwrap()
        .0
}

type Store = Session<Dispatch>;
type Owner = EntityRef<Order>;
fn edit<T>(s: &Store, f: impl FnMut(&mut Draft<'_, Dispatch, Edit>) -> Result<T, Error>) -> T {
    s.act::<Edit, _>(Run::Fresh, s.principal(), None, f)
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
        .produced::<Units>(&Wave::of(order, (carrier, 8)))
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
    let stats = || home.diagnostics().settlement_stats::<Units>(None).unwrap();
    let before = stats();
    edit(&s, |d| d.set(id, PickLine::CARRIER, 2));
    let work = stats().since(before);
    assert_eq!((work.executions, work.group_key_visits), (2, 2));
    assert_eq!(
        [1, 2, 3].map(|c| units(&s, order, c)),
        [Some(1), Some(2), Some(1)]
    );
    let before = stats();
    edit(&s, |d| d.set(id, PickLine::NOTE, 9));
    assert_eq!(stats(), before);
    edit(&s, |d| d.set(id, PickLine::UNITS, 5));
    let work = stats().since(before);
    assert_eq!((work.executions, work.group_key_visits), (1, 0));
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
            .produced::<Count>(&Loads::of(order, (1,)))
            .unwrap(),
        Some(2)
    );
    edit(&s, |d| d.delete(c));
    let head = s.pin().unwrap();
    assert_eq!(
        head.produced::<Units>(&Wave::of(order, (1, 8))).unwrap(),
        None
    );
    assert!(head.get(ticket).unwrap().is_none());
    assert!(matches!(
        head.resolve_name(name, NameSelection::Exact).unwrap(),
        ResolvedName::Retired { .. }
    ));
    assert_eq!(old.row(ticket).unwrap().carrier, 1);
    assert_eq!(
        head.produced::<Count>(&Loads::of(order, (1,))).unwrap(),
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

#[test]
fn emitted_members_exchange_keys_then_withdraw_and_reenter() {
    let (home, s) = world(&RamDisk::new());
    let (order, a, b, c) = edit(&s, |d| {
        let order = d.insert(Order { number: 1 })?;
        Ok((
            order,
            d.insert(line(order, 1))?,
            d.insert(line(order, 1))?,
            d.insert(line(order, 2))?,
        ))
    });
    let loads = || {
        let pin = s.pin().unwrap();
        [1, 2].map(|n| pin.produced::<Count>(&Loads::of(order, (n,))).unwrap())
    };
    let stats = || home.diagnostics().settlement_stats::<Count>(None).unwrap();
    assert_eq!(loads(), [Some(1), Some(1)]);
    let first = zone(&s, 1).unwrap();
    let before = stats();
    edit(&s, |d| d.set(b, PickLine::CARRIER, 2));
    let work = stats().since(before);
    assert_eq!((work.group_key_visits, work.executions), (2, 2));
    assert_eq!(loads(), [Some(1), Some(1)]);
    let before = stats();
    edit(&s, |d| d.set(a, PickLine::NOTE, 8));
    assert_eq!(stats(), before);
    edit(&s, |d| {
        d.delete(a)?;
        d.delete(b)?;
        d.delete(c)
    });
    assert_eq!(loads(), [None, None]);
    assert!(s.pin().unwrap().query(Badges).unwrap().rows().is_empty());
    assert_eq!(
        s.pin()
            .unwrap()
            .produced::<InZone>(&ByZone::of(order, (first,)))
            .unwrap(),
        None
    );
    edit(&s, |d| d.insert(line(order, 1)));
    assert_ne!(zone(&s, 1).unwrap(), first);
    assert_eq!(loads(), [Some(1), None]);
}

#[test]
fn branch_landing_and_reopen_bind_emitted_links_to_local_groups() {
    let disk = RamDisk::new();
    let (order, line_id, zone_id) = {
        let (_home, s) = world(&disk);
        let order = edit(&s, |d| d.insert(Order { number: 1 }));
        let branches = s.branches();
        let fork = branches.create("extra").unwrap();
        branches.switch(fork).unwrap();
        let line_id = edit(&s, |d| d.insert(line(order, 1)));
        let remote = zone(&s, 1).unwrap();
        let badge = || {
            s.pin().unwrap().query(Badges).unwrap().rows()[0]
                .id()
                .unwrap()
        };
        let printed = badge();
        let receipt = s
            .act::<Print, _>(Run::Fresh, s.principal(), None, |d| {
                d.insert(Receipt { badge: printed })
            })
            .and_then(Acted::executed)
            .unwrap()
            .0;
        branches.switch(worth_query_host::MAIN).unwrap();
        edit(&s, |d| d.insert(line(order, 1)));
        let local = zone(&s, 1).unwrap();
        let kept = badge();
        assert_ne!(kept, printed);
        assert_ne!(local, remote);
        branches.merge_branch(fork, None, None).unwrap();
        assert_eq!(s.pin().unwrap().row(receipt).unwrap().badge, kept);
        let badge = s.pin().unwrap().row(kept).unwrap();
        assert_eq!((badge.previous, badge.count), (1, 2));
        assert_eq!(units(&s, order, 1), Some(2));
        assert_eq!(zone(&s, 1), Some(local));
        let pin = s.pin().unwrap();
        assert_eq!(
            pin.produced::<InZone>(&ByZone::of(order, (local,)))
                .unwrap(),
            Some(2)
        );
        assert_eq!(
            pin.produced::<InZone>(&ByZone::of(order, (remote,)))
                .unwrap(),
            None
        );
        (order, line_id, local)
    };
    let (_home, s) = world(&disk);
    assert_eq!(
        s.pin()
            .unwrap()
            .produced::<InZone>(&ByZone::of(order, (zone_id,)))
            .unwrap(),
        Some(2)
    );
    edit(&s, |d| d.delete(line_id));
    assert_eq!(units(&s, order, 1), Some(1));
    assert_eq!(
        s.pin()
            .unwrap()
            .produced::<InZone>(&ByZone::of(order, (zone_id,)))
            .unwrap(),
        Some(1)
    );
}
