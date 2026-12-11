//! A guarantee is an edge with an id: rewired in place, its cap edited in
//! place. The graph laws judge the edge a rewire adds exactly as they
//! judge any other, and a rewire on one branch and a cap edit on another
//! touch different fields of the edge, so they merge without a conflict.
//! The edge follows its row through every merge, restore and delete: the
//! graph never holds an edge its row does not, nor the reverse.

use worth_query_decl::{EntityRef, RelationId};
use worth_query_host::{ConflictKind, Error, Resolutions, Session, Side};

use super::super::fixture::text;
use super::program::{
    act, diverge, home, member, merge, open_account, open_hub, Account, Bank, ClearingHub,
    Customer, Guarantees, Opened, Teller, NORTH, SOUTH, TELLER,
};

/// Two north customers, the first guaranteeing the second's account up
/// to 1,000; and a south account.
struct World {
    teller: Session<Bank>,
    hub: EntityRef<ClearingHub>,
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
        hub,
        guarantor,
        north,
        south,
        guarantee,
    }
}

type Edge = (EntityRef<Customer>, EntityRef<Account>, i64);

fn edge(world: &World) -> Option<Edge> {
    let read = act::<Teller, _>(&world.teller, |w| w.edge(world.guarantee)).unwrap();
    read.map(|(from, to, payload)| (from, to, payload.cap))
}

fn reaches(world: &World, from: EntityRef<Customer>) -> bool {
    reaches_to(world, from, world.north.account)
}

fn reaches_to(world: &World, from: EntityRef<Customer>, to: EntityRef<Account>) -> bool {
    let pin = world.teller.pin().unwrap();
    pin.reaches::<Guarantees>(from.id(), to.id()).unwrap()
}

/// Every conflict of `review` resolved toward `side`.
fn toward(conflicts: &[worth_query_host::MergeConflict], side: Side) -> Resolutions {
    let mut resolutions = Resolutions::new();
    for conflict in conflicts {
        resolutions.choose(conflict, side);
    }
    resolutions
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

#[test]
fn concurrent_rewires_of_one_edge_conflict_and_the_graph_follows_the_side_kept() {
    for side in [Side::Target, Side::Source] {
        let world = world();
        let (id, owner) = (world.guarantee, world.north.customer);
        let other = open_account(&world.teller, NORTH, world.hub, "other").account;
        let (fork, review) = diverge(
            &world.teller,
            |w| w.rewire(id, owner, world.north.account),
            |w| w.rewire(id, world.guarantor, other),
        );
        assert!(!review.conflicts().is_empty(), "two rewires of one edge");
        merge(&world.teller, fork, &toward(review.conflicts(), side));
        let (kept, lost) = match side {
            Side::Target => ((world.guarantor, other), (owner, world.north.account)),
            Side::Source => ((owner, world.north.account), (world.guarantor, other)),
        };
        assert_eq!(edge(&world), Some((kept.0, kept.1, 1_000)), "{side:?}");
        assert!(reaches_to(&world, kept.0, kept.1), "{side:?}");
        assert!(
            !reaches_to(&world, lost.0, lost.1),
            "{side:?}: no stray edge"
        );
        assert!(
            !reaches_to(&world, owner, other),
            "{side:?}: no crossed edge"
        );
        assert!(
            !reaches(&world, world.guarantor),
            "{side:?}: the old edge left"
        );
    }
}

#[test]
fn a_second_edge_on_one_pair_of_endpoints_is_refused() {
    let world = world();
    let (guarantor, account) = (world.guarantor, world.north.account);
    let refused = act::<Teller, _>(&world.teller, |w| {
        w.relate_identified(guarantor, account, Guarantees { cap: 5 })
    });
    assert!(matches!(refused, Err(Error::Relational(_))), "{refused:?}");
    act::<Teller, _>(&world.teller, |w| w.unrelate_identified(world.guarantee)).unwrap();
    assert!(
        !reaches(&world, guarantor),
        "one edge, removed with its one row"
    );
}

#[test]
fn an_identifiable_relation_refuses_anonymous_edges() {
    let world = world();
    let (guarantor, account) = (world.guarantor, world.north.account);
    let related = act::<Teller, _>(&world.teller, |w| {
        w.relate::<Guarantees>(guarantor, account)
    });
    assert!(
        matches!(related, Err(Error::Unsupported { .. })),
        "{related:?}"
    );
    let unrelated = act::<Teller, _>(&world.teller, |w| {
        w.unrelate::<Guarantees>(guarantor, account)
    });
    assert!(
        matches!(unrelated, Err(Error::Unsupported { .. })),
        "{unrelated:?}"
    );
    assert_eq!(edge(&world), Some((guarantor, account, 1_000)));
}

#[test]
fn deleting_an_endpoint_deletes_the_rows_of_its_edges() {
    let world = world();
    act::<Teller, _>(&world.teller, |w| w.delete(world.guarantor)).unwrap();
    // The row is gone, not left naming a deleted endpoint.
    assert_eq!(edge(&world), None);
    assert!(!reaches(&world, world.guarantor));
}

#[test]
fn an_edit_against_an_unrelate_resolves_toward_either_side_with_its_edge() {
    for (side, kept) in [(Side::Target, false), (Side::Source, true)] {
        let world = world();
        let id = world.guarantee;
        let (fork, review) = diverge(
            &world.teller,
            |w| w.set_payload(id, Guarantees::CAP, 2_000),
            |w| w.unrelate_identified(id),
        );
        let kinds: Vec<ConflictKind> = review.conflicts().iter().map(|c| c.kind()).collect();
        assert!(kinds.contains(&ConflictKind::ModifyDelete), "{kinds:?}");
        merge(&world.teller, fork, &toward(review.conflicts(), side));
        let expected = kept.then_some((world.guarantor, world.north.account, 2_000));
        assert_eq!(edge(&world), expected, "{side:?}");
        assert_eq!(reaches(&world, world.guarantor), kept, "{side:?}");
    }
}

#[test]
fn keeping_an_edge_edited_against_its_endpoints_delete_is_refused() {
    let world = world();
    let id = world.guarantee;
    let (fork, review) = diverge(
        &world.teller,
        |w| w.delete(world.guarantor),
        |w| w.set_payload(id, Guarantees::CAP, 2_000),
    );
    let branches = world.teller.branches();
    let keep = toward(review.conflicts(), Side::Target);
    let digest = branches.preview_merge(fork, &keep).unwrap().digest();
    let refused = branches.merge_branch(fork, &keep, Some(digest), None);
    assert!(
        refused.is_err(),
        "the edge's row would outlive its endpoint"
    );
    assert_eq!(
        edge(&world),
        Some((world.guarantor, world.north.account, 2_000))
    );
    let drop = toward(review.conflicts(), Side::Source);
    merge(&world.teller, fork, &drop);
    assert_eq!(edge(&world), None);
    assert!(!reaches(&world, world.guarantor));
}
