//! A guarantee is an edge with an id: rewired in place, its cap edited in
//! place. The graph laws judge the edge a rewire adds exactly as they
//! judge any other, and a rewire on one branch and a cap edit on another
//! touch different fields of the edge, so they merge without a conflict.

use worth_query_decl::{EntityRef, RelationId};
use worth_query_host::{Error, Resolutions, Session};

use super::super::fixture::text;
use super::program::{
    act, diverge, home, member, merge, open_account, open_hub, Bank, Customer, Guarantees, Opened,
    Teller, NORTH, SOUTH, TELLER,
};

/// Two north customers, the first guaranteeing the second's account up
/// to 1,000; and a south account.
struct World {
    teller: Session<Bank>,
    guarantor: EntityRef<Customer>,
    north: Opened,
    south: Opened,
    guarantee: RelationId<Guarantees>,
}

fn world() -> World {
    let home = home();
    let teller = member(&home, "teller", TELLER);
    let hub = open_hub(&teller);
    let north = open_account(&teller, NORTH, hub, "north");
    let south = open_account(&teller, SOUTH, hub, "south");
    let (guarantor, guarantee) = act::<Teller, _>(&teller, |w| {
        w.in_scope(NORTH);
        let guarantor = w.insert(Customer {
            name: text("guarantor"),
        })?;
        let edge = w.relate_identified(guarantor, north.account, Guarantees { cap: 1_000 })?;
        Ok((guarantor, edge))
    })
    .unwrap();
    World {
        teller,
        guarantor,
        north,
        south,
        guarantee,
    }
}

type Edge = (EntityRef<Customer>, EntityRef<super::program::Account>, i64);

fn edge(world: &World) -> Option<Edge> {
    let read = act::<Teller, _>(&world.teller, |w| w.edge(world.guarantee)).unwrap();
    read.map(|(from, to, payload)| (from, to, payload.cap))
}

fn reaches(world: &World, from: EntityRef<Customer>) -> bool {
    let pin = world.teller.pin().unwrap();
    let to = world.north.account.id();
    pin.reaches::<Guarantees>(from.id(), to).unwrap()
}

#[test]
fn an_identified_edge_reads_back_its_endpoints_and_payload() {
    let world = world();
    let read = edge(&world);
    assert_eq!(read, Some((world.guarantor, world.north.account, 1_000)));
    assert!(reaches(&world, world.guarantor));
}

#[test]
fn a_rewire_and_a_concurrent_cap_edit_merge_without_a_conflict() {
    let world = world();
    let (id, owner) = (world.guarantee, world.north.customer);
    let account = world.north.account;
    let (fork, review) = diverge(
        &world.teller,
        |w| w.rewire(id, owner, account),
        |w| w.set_payload(id, Guarantees::CAP, 2_000),
    );
    assert!(review.conflicts().is_empty(), "{:?}", review.conflicts());
    merge(&world.teller, fork, &Resolutions::new());
    assert_eq!(edge(&world), Some((owner, account, 2_000)));
    assert!(reaches(&world, owner));
    assert!(!reaches(&world, world.guarantor));
}

#[test]
fn a_rewire_across_partitions_is_judged_by_the_relations_laws() {
    let world = world();
    let (id, owner) = (world.guarantee, world.north.customer);
    let refused = act::<Teller, _>(&world.teller, |w| w.rewire(id, owner, world.south.account));
    assert!(matches!(refused, Err(Error::Relational(_))), "{refused:?}");
    assert_eq!(
        edge(&world),
        Some((world.guarantor, world.north.account, 1_000))
    );
}

#[test]
fn unrelating_an_identified_edge_removes_its_edge_and_its_row() {
    let world = world();
    act::<Teller, _>(&world.teller, |w| w.unrelate_identified(world.guarantee)).unwrap();
    assert_eq!(edge(&world), None);
    assert!(!reaches(&world, world.guarantor));
}

#[test]
fn rewiring_a_relation_without_edge_ids_does_not_compile() {
    trybuild::TestCases::new().compile_fail("tests/suite/ui/rewire_non_identifiable_relation.rs");
}
