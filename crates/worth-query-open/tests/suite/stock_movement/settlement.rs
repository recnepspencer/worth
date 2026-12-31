//! A field choice keeps its complete authored dependency chain. Emitted
//! sources are rebuilt by their producer even during single-parent replay.
use super::*;
use crate::suite::fixture::Ordinal;
use worth_query_decl::WorthProducer;
use worth_query_ops::OpsReadExt;

#[derive(WorthEntity)]
#[worth(name = "stock.stop")]
pub struct Stop {
    #[worth(link = Next)]
    pub next: Option<EntityRef<Stop>>,
    pub number: u64,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "stock.next", from = Stop, to = Stop, max_out = 1, on_delete = block)]
pub struct Next;

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "stock.transfer", from = Stop, to = Stop, on_delete = detach)]
pub struct Transfer;

#[derive(Clone, Debug, WorthBinaryValue)]
#[worth(name = "stock.route_op")]
#[repr(u8)]
pub enum RouteOp {
    SeedThree = 1,
    SetNext { row: Point, next: Option<Point> } = 2,
    SetNumber { row: Point, number: u64 } = 3,
    Delete { row: Point } = 4,
    RelateTransfer { from: Point, to: Point } = 5,
}

pub type Route = RouteStock;
#[worth_query_host::action(name = "stock.route", writes(Stop, Transfer))]
pub fn route_stock(
    d: &mut worth_query_host::Draft<'_, Routes, Route>,
    ops: worth_query_decl::BoundedVec<RouteOp, 4096>,
) -> Result<Vec<Point>, Error> {
    let mut ids = Vec::new();
    for op in ops.as_slice().iter().cloned() {
        match op {
            RouteOp::SeedThree => {
                for number in [1, 2, 3] {
                    ids.push(d.insert(Stop { next: None, number })?);
                }
            }
            RouteOp::SetNext { row, next } => d.set(row, Stop::NEXT, next)?,
            RouteOp::SetNumber { row, number } => d.set(row, Stop::NUMBER, number)?,
            RouteOp::Delete { row } => d.delete(row)?,
            RouteOp::RelateTransfer { from, to } => d.relate::<Transfer>(from, to)?,
        }
    }
    Ok(ids)
}

worth_program! {
    pub struct Routes;
    name: "stock.routes",



    declare: [Stop, Route, Next, Transfer],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

type Point = EntityRef<Stop>;

fn route(ascending: bool) -> Result<(Session<Routes>, [Point; 3]), Error> {
    let (home, _) =
        worth_query_open::HomeBuilder::<Routes>::new(RamMedia::new(&RamDisk::new()), config())
            .open()?;
    let who = principal(&home, "manager", OWNER);
    let s = home.session(who)?;
    let (raw, _) = s
        .act(Run::fresh(Route {
            ops: worth_query_decl::BoundedVec::new(vec![RouteOp::SeedThree]).unwrap(),
        }))?
        .executed()?;
    let mut ids = [raw[0], raw[1], raw[2]];
    ids.sort_by_key(|id| id.id());
    if !ascending {
        ids.reverse();
    }
    assert_eq!(ids[0].id() < ids[1].id(), ascending);
    Ok((s, ids))
}

fn land(s: &Session<Routes>, fork: worth_query_host::BranchId, source: Point, keep: Side) -> Test {
    let branches = s.branches();
    let mut review = branches.review(worth_query_host::ReviewTarget::Merge(fork))?;
    assert!(review
        .conflicts()
        .iter()
        .all(|c| !matches!(c, worth_query_host::Conflict::Relation { .. })));
    let [conflict] = review.conflicts() else {
        return Err("expected exactly one disputed link".into());
    };
    assert_eq!(conflict.matches_field(Stop::NEXT), Some(source));
    let conflict = conflict.clone();
    review.resolve(&conflict, keep)?;
    review.refresh()?;
    assert!(review.conflicts().is_empty(), "{:?}", review.conflicts());
    let LandingOutcome::Landed { .. } = review.commit(None, None)? else {
        return Err("resolved link did not land".into());
    };
    Ok(())
}

fn linked(s: &Session<Routes>, a: Point, b: Point) -> Test {
    let pin = s.pin()?;
    assert_eq!(pin.row(a)?.next, Some(b));
    assert!(pin.exists(b)?);
    assert!(pin.edge::<Next>(a, b)?);
    let reverse = pin.neighbors_in::<Next>(b, 2)?;
    assert_eq!(reverse.steps().len(), 1);
    assert_eq!(reverse.steps()[0].1.id()?, a);
    Ok(())
}

#[test]
fn a_chosen_replacement_restores_its_own_deleted_target() -> Test {
    for ascending in [false, true] {
        for side in [Side::Source, Side::Target] {
            let (s, [a, x, t]) = route(ascending)?;
            s.act(Run::fresh(Route {
                ops: worth_query_decl::BoundedVec::new(vec![RouteOp::SetNext {
                    row: a,
                    next: Some(x),
                }])
                .unwrap(),
            }))?
            .executed()?;
            let branches = s.branches();
            let fork = branches.create("delete_new")?;
            branches.switch(fork)?;
            s.act(Run::fresh(Route {
                ops: worth_query_decl::BoundedVec::new(vec![RouteOp::Delete { row: t }]).unwrap(),
            }))?
            .executed()?;
            branches.switch(MAIN)?;
            s.act(Run::fresh(Route {
                ops: worth_query_decl::BoundedVec::new(vec![
                    RouteOp::SetNext {
                        row: a,
                        next: Some(t),
                    },
                    RouteOp::Delete { row: x },
                ])
                .unwrap(),
            }))?
            .executed()?;
            land(&s, fork, a, side)?;
            let (kept, gone) = if side == Side::Source { (x, t) } else { (t, x) };
            linked(&s, a, kept)?;
            assert!(!s.pin()?.exists(gone)?);
        }
    }
    Ok(())
}

#[test]
fn restoring_a_bound_chain_is_independent_of_source_order() -> Test {
    for ascending in [false, true] {
        let (s, [a, b, c]) = route(ascending)?;
        s.act(Run::fresh(Route {
            ops: worth_query_decl::BoundedVec::new(vec![RouteOp::SetNext {
                row: b,
                next: Some(c),
            }])
            .unwrap(),
        }))?
        .executed()?;
        let branches = s.branches();
        let fork = branches.create("remove_tail")?;
        branches.switch(fork)?;
        s.act(Run::fresh(Route {
            ops: worth_query_decl::BoundedVec::new(vec![
                RouteOp::Delete { row: b },
                RouteOp::Delete { row: c },
            ])
            .unwrap(),
        }))?
        .executed()?;
        branches.switch(MAIN)?;
        s.act(Run::fresh(Route {
            ops: worth_query_decl::BoundedVec::new(vec![RouteOp::SetNext {
                row: a,
                next: Some(b),
            }])
            .unwrap(),
        }))?
        .executed()?;
        land(&s, fork, a, Side::Target)?;
        linked(&s, a, b)?;
        linked(&s, b, c)?;
    }
    Ok(())
}

#[test]
fn keeping_an_edited_stop_does_not_revive_its_deleted_transfer_destination() -> Test {
    use worth_query_host::SnapshotRead;

    let (s, [_, b, c]) = route(true)?;
    s.act(Run::fresh(Route {
        ops: worth_query_decl::BoundedVec::new(vec![RouteOp::RelateTransfer { from: b, to: c }])
            .unwrap(),
    }))?
    .executed()?;
    let branches = s.branches();
    let fork = branches.create("remove_stops")?;
    branches.switch(fork)?;
    s.act(Run::fresh(Route {
        ops: worth_query_decl::BoundedVec::new(vec![
            RouteOp::Delete { row: b },
            RouteOp::Delete { row: c },
        ])
        .unwrap(),
    }))?
    .executed()?;
    branches.switch(MAIN)?;
    s.act(Run::fresh(Route {
        ops: worth_query_decl::BoundedVec::new(vec![RouteOp::SetNumber { row: b, number: 42 }])
            .unwrap(),
    }))?
    .executed()?;

    let mut review = branches.review(worth_query_host::ReviewTarget::Merge(fork))?;
    let [conflict] = review.conflicts() else {
        return Err("expected one edit against deletion".into());
    };
    assert!(matches!(
        conflict,
        worth_query_host::Conflict::Delete { .. }
    ));
    assert_eq!(conflict.entity(), b.id());
    let conflict = conflict.clone();
    review.resolve(&conflict, Side::Target)?;
    review.with_candidate(|pin| {
        assert_eq!(pin.row(b)?.number, 42);
        assert!(!pin.exists(c)?);
        assert!(!pin.edge::<Transfer>(b, c)?);
        Ok(())
    })?;
    assert!(matches!(
        review.commit(None, None)?,
        LandingOutcome::Landed { .. }
    ));
    let pin = s.pin()?;
    assert_eq!(pin.row(b)?.number, 42);
    assert!(!pin.exists(c)?);
    assert!(pin.neighbors::<Transfer>(b, 2)?.steps().is_empty());
    Ok(())
}

#[test]
fn a_transfer_returns_only_when_a_bound_link_restores_its_other_end() -> Test {
    for ascending in [false, true] {
        for bound in [false, true] {
            let (s, [a, b, c]) = route(ascending)?;
            let mut setup = vec![
                RouteOp::RelateTransfer { from: b, to: c },
                RouteOp::SetNext {
                    row: c,
                    next: Some(b),
                },
            ];
            if bound {
                setup.push(RouteOp::SetNext {
                    row: b,
                    next: Some(c),
                });
            }
            s.act(Run::fresh(Route {
                ops: worth_query_decl::BoundedVec::new(setup).unwrap(),
            }))?
            .executed()?;
            let branches = s.branches();
            let fork = branches.create("remove_cycle")?;
            branches.switch(fork)?;
            let mut remove = Vec::new();
            if bound {
                remove.push(RouteOp::SetNext { row: b, next: None });
            }
            remove.push(RouteOp::Delete { row: c });
            remove.push(RouteOp::Delete { row: b });
            s.act(Run::fresh(Route {
                ops: worth_query_decl::BoundedVec::new(remove).unwrap(),
            }))?
            .executed()?;
            branches.switch(MAIN)?;
            s.act(Run::fresh(Route {
                ops: worth_query_decl::BoundedVec::new(vec![RouteOp::SetNext {
                    row: a,
                    next: Some(b),
                }])
                .unwrap(),
            }))?
            .executed()?;
            land(&s, fork, a, Side::Target)?;
            let pin = s.pin()?;
            assert_eq!(pin.row(a)?.next, Some(b));
            assert_eq!(pin.exists(c)?, bound);
            assert_eq!(pin.edge::<Transfer>(b, c)?, bound);
            assert_eq!(
                pin.neighbors::<Transfer>(b, 2)?.steps().len(),
                usize::from(bound)
            );
            if bound {
                // B's first scan found C absent. Restoring C closes the
                // cycle and brings the transfer back from its reverse half.
                linked(&s, b, c)?;
                assert_eq!(pin.row(c)?.next, Some(b));
                assert_eq!(pin.neighbors_in::<Next>(b, 3)?.steps().len(), 2);
                assert_eq!(pin.neighbors_in::<Transfer>(c, 2)?.steps()[0].1.id()?, b);
            } else {
                linked(&s, a, b)?;
            }
        }
    }
    Ok(())
}

#[derive(WorthEntity)]
#[worth(name = "stock.warehouse")]
pub struct Warehouse {
    pub number: u64,
}

#[derive(WorthEntity)]
#[worth(name = "stock.rack", disclosed_with = Warehouse, via = warehouse)]
pub struct Rack {
    pub warehouse: EntityRef<Warehouse>,
    pub aisle: u64,
}

#[derive(WorthEntity)]
#[worth(name = "stock.order", disclosed_with = Warehouse, via = warehouse)]
pub struct Order {
    pub warehouse: EntityRef<Warehouse>,
    #[worth(link = Assigned)]
    pub rack: EntityRef<Rack>,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "stock.assigned", from = Order, to = Rack, max_out = 1, on_delete = block)]
pub struct Assigned;

#[derive(WorthEntity)]
#[worth(name = "stock.ticket", disclosed_with = Warehouse, via = warehouse, local_key = Ordinal)]
pub struct Ticket {
    pub warehouse: EntityRef<Warehouse>,
    #[worth(link = Pick)]
    pub rack: EntityRef<Rack>,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "stock.pick", from = Ticket, to = Rack, max_out = 1, on_delete = block)]
pub struct Pick;

#[derive(Clone, Debug, WorthBinaryValue)]
#[worth(name = "stock.place_op")]
#[repr(u8)]
pub enum PlaceOp {
    InsertWarehouse {
        number: u64,
    } = 1,
    SeedRackAndOrder {
        warehouse: EntityRef<Warehouse>,
    } = 2,
    ReassignRack {
        warehouse: EntityRef<Warehouse>,
        order: EntityRef<Order>,
        old_rack: EntityRef<Rack>,
    } = 3,
}

#[derive(Debug, Default)]
pub struct PlaceOut {
    pub warehouses: Vec<EntityRef<Warehouse>>,
    pub racks: Vec<EntityRef<Rack>>,
    pub orders: Vec<EntityRef<Order>>,
}

#[worth_query_host::action(name = "stock.place", writes(Warehouse, Order, Rack))]
pub fn place(
    d: &mut worth_query_host::Draft<'_, Orders, Place>,
    op: PlaceOp,
) -> Result<PlaceOut, Error> {
    let mut out = PlaceOut::default();
    match op {
        PlaceOp::InsertWarehouse { number } => {
            out.warehouses.push(d.insert(Warehouse { number })?);
        }
        PlaceOp::SeedRackAndOrder { warehouse } => {
            let rack = d.insert(Rack {
                warehouse,
                aisle: 1,
            })?;
            let order = d.insert(Order { warehouse, rack })?;
            out.racks.push(rack);
            out.orders.push(order);
        }
        PlaceOp::ReassignRack {
            warehouse,
            order,
            old_rack,
        } => {
            let next = d.insert(Rack {
                warehouse,
                aisle: 2,
            })?;
            d.set(order, Order::RACK, next)?;
            d.delete(old_rack)?;
            out.racks.push(next);
        }
    }
    Ok(out)
}

#[derive(WorthProducer)]
#[worth(name = "stock.print", subject = Order, output = u64, emits(Ticket), reads(Order::RACK, Rack::WAREHOUSE))]
pub struct Print;

worth_program! {
    pub struct Orders;
    name: "stock.orders",




    declare: [Warehouse, Rack, Order, Ticket, Print, Place, Assigned, Pick],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

struct Shipment {
    s: Session<Orders>,
    rack: EntityRef<Rack>,
    order: EntityRef<Order>,
    ticket: EntityRef<Ticket>,
}

fn shipment() -> Result<Shipment, Error> {
    let (home, _) =
        worth_query_open::HomeBuilder::<Orders>::new(RamMedia::new(&RamDisk::new()), config())
            .bind_row_producer::<Print>(|reads, order, rows| {
                let rack = reads.read_field(order, Order::RACK)?;
                rows.put(Ordinal(0), NewTicket { rack: rack.into() })?;
                Ok(1)
            })
            .open()?;
    let who = principal(&home, "manager", OWNER);
    let s = home.session(who)?;
    let (w_out, _) = s
        .act(Run::fresh(Place {
            op: PlaceOp::InsertWarehouse { number: 1 },
        }))?
        .executed()?;
    let warehouse = w_out.warehouses[0];
    let (out, _) = s
        .act(Run::fresh(Place {
            op: PlaceOp::SeedRackAndOrder { warehouse },
        }))?
        .executed()?;
    let (rack, order) = (out.racks[0], out.orders[0]);
    let pin = s.pin()?;
    let ticket = pin.neighbors_in::<Pick>(rack, 2)?.steps()[0].1.id()?;
    assert_eq!(pin.row(ticket)?.rack, rack);
    Ok(Shipment {
        s,
        rack,
        order,
        ticket,
    })
}

#[test]
fn reverting_an_order_retracts_its_emitted_link_with_the_authored_target() -> Test {
    let Shipment {
        s,
        rack,
        order,
        ticket,
    } = shipment()?;
    s.branches().revert_commit(s.pin()?.commit())?;
    let pin = s.pin()?;
    assert!(!pin.exists(order)?);
    assert!(!pin.exists(rack)?);
    assert!(!pin.exists(ticket)?);
    Ok(())
}

#[test]
fn cherry_picking_a_repoint_rebuilds_the_emitted_link_after_target_deletion() -> Test {
    let Shipment {
        s,
        rack,
        order,
        ticket,
    } = shipment()?;
    let branches = s.branches();
    let fork = branches.create("reassign")?;
    branches.switch(fork)?;
    let warehouse = s.pin()?.row(order)?.warehouse;
    let (out, _) = s
        .act(Run::fresh(Place {
            op: PlaceOp::ReassignRack {
                warehouse,
                order,
                old_rack: rack,
            },
        }))?
        .executed()?;
    let next = out.racks[0];
    let change = s.pin()?.commit();
    branches.switch(MAIN)?;
    branches.cherry_pick(change)?;
    let pin = s.pin()?;
    assert!(!pin.exists(rack)?);
    assert_eq!(pin.row(order)?.rack, next);
    assert_eq!(pin.row(ticket)?.rack, next);
    assert!(pin.edge::<Assigned>(order, next)?);
    assert!(pin.edge::<Pick>(ticket, next)?);
    assert_eq!(
        pin.neighbors_in::<Pick>(next, 2)?.steps()[0].1.id()?,
        ticket
    );
    Ok(())
}

#[test]
fn two_edges_on_one_deleted_endpoint_resolve_independently_in_opposite_directions() -> Test {
    use worth_query_host::{Conflict, Resolution};

    let (s, [a, b, c]) = route(true)?;
    let branches = s.branches();
    let fork = branches.create("drop_and_link")?;
    // Source deletes `c` (the shared endpoint); target adds two distinct edges
    // anchored on `c` (`c -> a` and `c -> b`).
    branches.switch(fork)?;
    s.act(Run::fresh(Route {
        ops: worth_query_decl::BoundedVec::new(vec![RouteOp::Delete { row: c }]).unwrap(),
    }))?
    .executed()?;
    branches.switch(MAIN)?;
    s.act(Run::fresh(Route {
        ops: worth_query_decl::BoundedVec::new(vec![
            RouteOp::RelateTransfer { from: c, to: a },
            RouteOp::RelateTransfer { from: c, to: b },
        ])
        .unwrap(),
    }))?
    .executed()?;

    let mut review = branches.review(worth_query_host::ReviewTarget::Merge(fork))?;
    let edges: Vec<Conflict> = review
        .conflicts()
        .iter()
        .filter(|item| {
            matches!(
                item,
                Conflict::Relation {
                    directions: None,
                    ..
                }
            )
        })
        .cloned()
        .collect();
    assert_eq!(
        edges.len(),
        2,
        "expected two relation conflicts on one endpoint"
    );
    assert_eq!(edges[0].entity(), c.id());
    assert_eq!(edges[1].entity(), c.id());
    assert_ne!(
        edges[0], edges[1],
        "distinct edge conflicts on the same endpoint must not compare equal"
    );

    review.resolve(&edges[0], Side::Target)?;
    review.resolve(&edges[1], Side::Source)?;

    assert_eq!(
        review.chosen(&edges[0])?,
        Some(Resolution::Side(Side::Target))
    );
    assert_eq!(
        review.chosen(&edges[1])?,
        Some(Resolution::Side(Side::Source))
    );
    Ok(())
}
