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
    Session, SnapshotRead,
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
#[worth(producer="stock.units",subject=Wave,reads(PickLine::UNITS),output=u64)]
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
#[worth(producer="stock.in_zone",subject=ByZone,reads(Ticket::COUNT),departing(Badge::COUNT),emits(Badge),output=u64)]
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
#[worth(producer="stock.issue",subject=Wave,emits(Ticket,Zone),output=u64)]
pub struct Issue;

#[derive(WorthQuery)]
#[worth(query="stock.tickets",from=Ticket,public,order_by(carrier))]
pub struct Tickets;

#[derive(WorthGroup)]
#[worth(group="stock.ticket_wave",groups(Ticket by (Ticket::COUNT)))]
pub struct Loads;

#[derive(WorthProducer)]
#[worth(producer="stock.loads",subject=Loads,output=u64)]
pub struct Count;

#[derive(WorthSchema)]
#[worth(entity="stock.manifest",disclosed_with=Order,via=order,emitted_key=Slot)]
pub struct Manifest {
    pub order: EntityRef<Order>,
    pub size: u64,
    pub total: u64,
    pub previous: u64,
    #[worth(link=Paired)]
    pub paired: EntityRef<Manifest>,
}

#[derive(WorthSchema)]
#[worth(relation="stock.paired",from=Manifest,to=Manifest,max_out=1,on_delete=block)]
pub struct Paired;

#[derive(WorthProducer)]
#[worth(producer="stock.publish",subject=Loads,output=u64,emits(Manifest),
    reads(Order::NUMBER,Ticket::CARRIER),departing(Manifest::TOTAL))]
pub struct Publish;

#[derive(WorthQuery)]
#[worth(query="stock.manifests",from=Manifest,public,order_by(size))]
pub struct Manifests;

worth_program! {
    pub struct Dispatch;
    name:"stock.dispatching", entities:[Order,PickLine,Ticket,Zone,Badge,Receipt,Manifest],relations:[Assigned,Printed,Paired],actions:[Edit,Print],
    producers:[Units,Issue,Count,InZone,Publish],queries:[Tickets,Badges,Manifests],naming:[Names],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

fn open(disk: &RamDisk) -> Home<Dispatch> {
    Home::<Dispatch>::builder(RamMedia::new(disk), config())
        .produce::<Units>(|reads, wave| {
            let members = reads.members(&wave)?;
            assert!(members.windows(2).all(|w| w[0] < w[1]));
            members
                .into_iter()
                .try_fold(0, |sum, id| Ok(sum + reads.field(id, PickLine::UNITS)?))
        })
        .produce_rows::<Issue>(|reads, wave, rows| {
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
        .produce_rows::<InZone>(|r, g, rows| {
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
        .produce_rows::<Publish>(|r, group, rows| {
            let size = group.key().0;
            let total = r.members(&group)?.into_iter().try_fold(0, |sum, id| {
                r.field(id, Ticket::CARRIER).map(|value| sum + value)
            })?;
            let previous = match r.departing::<Manifest>()?.as_slice() {
                [] => 0,
                [prior] => {
                    assert_eq!(prior.key(), &Slot(size));
                    prior.field(Manifest::TOTAL)?
                }
                _ => panic!("another subject's image"),
            };
            let other = if r.field(group.owner(), Order::NUMBER)? == 2 {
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
        .produce::<Count>(|r, g| Ok(r.members(&g)?.len() as u64))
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
        .produced::<Units>(&worth_query_decl::GroupRef::<Wave>::new(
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
    let stats = || home.diagnostics().settlement_stats::<Units>(None).unwrap();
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
            .produced::<Count>(&worth_query_decl::GroupRef::<Loads>::new(order, (1,)))
            .unwrap(),
        Some(2)
    );
    edit(&s, |d| d.delete(c));
    let head = s.pin().unwrap();
    assert_eq!(
        head.produced::<Units>(&worth_query_decl::GroupRef::<Wave>::new(order, (1, 8)))
            .unwrap(),
        None
    );
    assert!(head.get(ticket).unwrap().is_none());
    assert!(matches!(
        head.resolve_name(name, NameSelection::Exact).unwrap(),
        ResolvedName::Retired { .. }
    ));
    assert_eq!(old.row(ticket).unwrap().carrier, 1);
    assert_eq!(
        head.produced::<Count>(&worth_query_decl::GroupRef::<Loads>::new(order, (1,)))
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
        [1, 2].map(|n| {
            pin.produced::<Count>(&worth_query_decl::GroupRef::<Loads>::new(order, (n,)))
                .unwrap()
        })
    };
    let stats = || home.diagnostics().settlement_stats::<Count>(None).unwrap();
    assert_eq!(loads(), [Some(1), Some(1)]);
    let first = zone(&s, 1).unwrap();
    let before = stats();
    edit(&s, |d| d.set(b, PickLine::CARRIER, 2));
    let work = stats().since(before).unwrap();
    assert_eq!(
        (work.settlement.group_key_visits, work.settlement.executions),
        (2, 2)
    );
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
            .produced::<InZone>(&worth_query_decl::GroupRef::<ByZone>::new(order, (first,)))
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
            pin.produced::<InZone>(&worth_query_decl::GroupRef::<ByZone>::new(order, (local,)))
                .unwrap(),
            Some(2)
        );
        assert_eq!(
            pin.produced::<InZone>(&worth_query_decl::GroupRef::<ByZone>::new(order, (remote,)))
                .unwrap(),
            None
        );
        (order, line_id, local)
    };
    let (_home, s) = world(&disk);
    assert_eq!(
        s.pin()
            .unwrap()
            .produced::<InZone>(&worth_query_decl::GroupRef::<ByZone>::new(
                order,
                (zone_id,)
            ))
            .unwrap(),
        Some(2)
    );
    edit(&s, |d| d.delete(line_id));
    assert_eq!(units(&s, order, 1), Some(1));
    assert_eq!(
        s.pin()
            .unwrap()
            .produced::<InZone>(&worth_query_decl::GroupRef::<ByZone>::new(
                order,
                (zone_id,)
            ))
            .unwrap(),
        Some(1)
    );
}

#[test]
fn cross_group_targets_see_only_their_own_departing_image() {
    let (_home, s) = world(&RamDisk::new());
    let (order, a, b) = edit(&s, |d| {
        let order = d.insert(Order { number: 2 })?;
        let a = d.insert(line(order, 4))?;
        let b = d.insert(line(order, 7))?;
        d.insert(line(order, 7))?;
        Ok((order, a, b))
    });
    let ids = || {
        s.pin()
            .unwrap()
            .query(Manifests)
            .unwrap()
            .rows()
            .iter()
            .map(|r| r.id().unwrap())
            .collect::<Vec<_>>()
    };
    let pair = ids();
    assert_eq!(pair.len(), 2);
    let image = |id: EntityRef<Manifest>| {
        let row = s.pin().unwrap().row(id).unwrap();
        (row.total, row.previous, row.paired)
    };
    assert_eq!(image(pair[0]), (4, 0, pair[1]));
    assert_eq!(image(pair[1]), (7, 0, pair[0]));
    // Exchange all the members, retaining both occupied addresses.
    edit(&s, |d| d.set(b, PickLine::CARRIER, 4));
    assert_eq!(ids(), pair);
    assert_eq!(image(pair[0]), (7, 4, pair[1]));
    assert_eq!(image(pair[1]), (4, 7, pair[0]));
    let head = s.pin().unwrap().commit();
    let broken = s
        .act::<Edit, _>(Run::Fresh, s.principal(), None, |d| d.delete(a))
        .and_then(Acted::executed);
    assert!(
        matches!(broken, Err(Error::BrokenReference(_))),
        "{broken:?}"
    );
    assert_eq!(s.pin().unwrap().commit(), head);
    edit(&s, |d| {
        d.set(order, Order::NUMBER, 1)?;
        d.delete(a)
    });
    assert_eq!(ids(), [pair[0]]);
    assert_eq!(image(pair[0]), (11, 7, pair[0]));
    assert_eq!(
        s.pin()
            .unwrap()
            .produced::<Publish>(&worth_query_decl::GroupRef::<Loads>::new(order, (2,)))
            .unwrap(),
        None
    );
    assert!(s.pin().unwrap().get(pair[1]).unwrap().is_none());
    edit(&s, |d| d.insert(line(order, 4)));
    assert_eq!(image(ids()[1]).1, 0, "re-entry has no departed donor");
}

#[test]
fn departing_grants_no_current_value_cycle() {
    use worth_query_decl::{ProgramDecl, WorthProgram};
    #[derive(WorthProducer)]
    #[worth(producer="stock.cyclic",subject=Loads,emits(Manifest),
        reads(Manifest::TOTAL),departing(Manifest::TOTAL))]
    struct Cyclic;
    let parts = worth_query_decl::ProgramParts {
        producers: &[
            Units::PRODUCER,
            Issue::PRODUCER,
            Count::PRODUCER,
            InZone::PRODUCER,
            Cyclic::PRODUCER,
        ],
        ..Dispatch::PARTS
    };
    let error = ProgramDecl::assemble("stock.dispatching", 1, &parts)
        .err()
        .unwrap();
    assert!(error.to_string().contains("cycle"), "{error}");
}
