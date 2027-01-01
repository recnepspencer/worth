//! A guarantee is an edge with an id: rewired in place, its cap edited in
//! place. The graph laws judge the edge a rewire adds exactly as they
//! judge any other, and a rewire on one branch and a cap edit on another
//! touch different fields of the edge, so they merge without a conflict.
//! The edge follows its row through every merge, restore and delete, and
//! within one action before it next deletes: the graph never holds an edge
//! its row does not, nor the reverse.

use worth_query_decl::lowering::RelationId;
use worth_query_decl::EntityRef;
use worth_query_host::{ConflictReview, Session, Side};
use worth_query_ops::OpsReadExt;

use super::super::fixture::text;
use super::program::{
    act, act_teller, diverge, home, member, merge, open_account, open_hub, Account, Bank, BankOp,
    ClearingHub, Customer, Draw, Guarantees, Opened, NORTH, SOUTH, TELLER,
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
    let out = act_teller(
        &teller,
        [
            BankOp::InScope { scope: NORTH },
            BankOp::InsertCustomer {
                name: text("guarantor"),
            },
            BankOp::RelateGuaranteesOnLastCustomer {
                to: north.account,
                cap: 1_000,
            },
        ],
    )
    .unwrap();
    World {
        teller,
        hub,
        guarantor: out.customers[0],
        north,
        south,
        guarantee: out.guarantees[0].edge(),
    }
}

type Edge = (EntityRef<Customer>, EntityRef<Account>, i64);

fn edge(world: &World) -> Option<Edge> {
    world
        .teller
        .act_ephemeral(super::program::InspectGuarantee {
            id: world.guarantee.id().to_le_bytes(),
        })
        .unwrap()
}

fn guarantees(world: &World, from: EntityRef<Customer>) -> bool {
    guarantees_to(world, from, world.north.account)
}

fn guarantees_to(world: &World, from: EntityRef<Customer>, to: EntityRef<Account>) -> bool {
    let pin = world.teller.pin().unwrap();
    pin.edge::<Guarantees>(from, to).unwrap()
}

/// Every conflict of `review` resolved toward `side`.
fn toward(review: &ConflictReview<Bank>, side: Side) -> ConflictReview<Bank> {
    let mut choices = review.clone_merge().unwrap();
    for c in review.conflicts() {
        choices.resolve(c, side).unwrap();
    }
    choices
}

#[test]
fn an_identified_edge_reads_back_its_endpoints_and_payload() {
    let world = world();
    let read = edge(&world);
    assert_eq!(read, Some((world.guarantor, world.north.account, 1_000)));
    assert!(guarantees(&world, world.guarantor));
}

// OWNER and CAP both occupy position zero, on different layouts.
impl
    worth_query_decl::lowering::WritesField<
        Account,
        <Account as worth_query_decl::lowering::GroupField<{ Account::OWNER.position() }>>::Marker,
    > for Draw
{
}

#[test]
fn a_declared_counter_and_edge_payload_do_not_grant_other_rows_the_same_slot() {
    let world = world();
    let id = world.north.account;
    act(
        &world.teller,
        Draw {
            account: id,
            delta: 25,
            guarantee_id: Some(
                worth_query_decl::InlineBytes::new(world.guarantee.id().to_le_bytes()).unwrap(),
            ),
            guarantee_cap: 975,
            try_owner: None,
        },
    )
    .unwrap();
    assert_eq!(edge(&world), Some((world.guarantor, id, 975)));
    assert_eq!(
        world
            .teller
            .pin()
            .unwrap()
            .view(id)
            .unwrap()
            .balance
            .total(),
        125
    );
    let answer = act(
        &world.teller,
        Draw {
            account: id,
            delta: 0,
            guarantee_id: None,
            guarantee_cap: 0,
            try_owner: Some(world.guarantor),
        },
    );
    assert!(
        matches!(
            answer,
            Err(ref __e) if __e.code() == "HOST_UNDECLARED_WRITE"),
        "{answer:?}"
    );
}

#[test]
fn a_rewire_and_a_concurrent_cap_edit_merge_without_a_conflict() {
    let world = world();
    let (id, owner) = (world.guarantee.id(), world.north.customer);
    let account = world.north.account;
    let (fork, review) = diverge(
        &world.teller,
        [BankOp::RewireGuarantees {
            id,
            from: owner,
            to: account,
        }],
        [BankOp::SetGuaranteesCap { id, cap: 2_000 }],
    );
    assert!(review.conflicts().is_empty(), "{:?}", review.conflicts());
    merge(&world.teller, fork, None);
    assert_eq!(edge(&world), Some((owner, account, 2_000)));
    assert!(guarantees(&world, owner));
    assert!(!guarantees(&world, world.guarantor));
}

#[test]
fn a_rewire_across_partitions_is_judged_by_the_relations_laws() {
    let world = world();
    let (id, owner) = (world.guarantee.id(), world.north.customer);
    let refused = act_teller(
        &world.teller,
        [BankOp::RewireGuarantees {
            id,
            from: owner,
            to: world.south.account,
        }],
    );
    assert!(
        matches!(refused, Err(ref e) if e.code().starts_with("REL_")),
        "{refused:?}"
    );
    assert_eq!(
        edge(&world),
        Some((world.guarantor, world.north.account, 1_000))
    );
}

#[test]
fn unrelating_an_identified_edge_removes_its_edge_and_its_row() {
    let world = world();
    act_teller(
        &world.teller,
        [BankOp::UnrelateGuarantees {
            id: world.guarantee.id(),
        }],
    )
    .unwrap();
    assert_eq!(edge(&world), None);
    assert!(!guarantees(&world, world.guarantor));
}

#[test]
fn concurrent_rewires_of_one_edge_conflict_and_the_graph_follows_the_side_kept() {
    for side in [Side::Target, Side::Source] {
        let world = world();
        let (id, owner) = (world.guarantee.id(), world.north.customer);
        let other = open_account(&world.teller, NORTH, world.hub, "other").account;
        let (fork, review) = diverge(
            &world.teller,
            [BankOp::RewireGuarantees {
                id,
                from: owner,
                to: world.north.account,
            }],
            [BankOp::RewireGuarantees {
                id,
                from: world.guarantor,
                to: other,
            }],
        );
        assert!(!review.conflicts().is_empty(), "two rewires of one edge");
        merge(&world.teller, fork, Some(&toward(&review, side)));
        let (kept, lost) = match side {
            Side::Target => ((world.guarantor, other), (owner, world.north.account)),
            Side::Source => ((owner, world.north.account), (world.guarantor, other)),
        };
        assert_eq!(edge(&world), Some((kept.0, kept.1, 1_000)), "{side:?}");
        assert!(guarantees_to(&world, kept.0, kept.1), "{side:?}");
        assert!(
            !guarantees_to(&world, lost.0, lost.1),
            "{side:?}: no stray edge"
        );
        assert!(
            !guarantees_to(&world, owner, other),
            "{side:?}: no crossed edge"
        );
        assert!(
            !guarantees(&world, world.guarantor),
            "{side:?}: the old edge left"
        );
    }
}

#[test]
fn a_second_edge_on_one_pair_of_endpoints_is_refused() {
    let world = world();
    let (guarantor, account) = (world.guarantor, world.north.account);
    let refused = act_teller(
        &world.teller,
        [BankOp::RelateGuarantees {
            from: guarantor,
            to: account,
            cap: 5,
        }],
    );
    assert!(
        matches!(refused, Err(ref e) if e.code().starts_with("REL_")),
        "{refused:?}"
    );
    act_teller(
        &world.teller,
        [BankOp::UnrelateGuarantees {
            id: world.guarantee.id(),
        }],
    )
    .unwrap();
    assert!(
        !guarantees(&world, guarantor),
        "one edge, removed with its one row"
    );
}

#[test]
fn an_identifiable_relation_refuses_anonymous_edges() {
    let world = world();
    let (guarantor, account) = (world.guarantor, world.north.account);
    let related = act_teller(
        &world.teller,
        [BankOp::RelateGuaranteesAnon {
            from: guarantor,
            to: account,
        }],
    );
    assert!(
        matches!(related, Err(ref e) if e.code() == "HOST_UNSUPPORTED"),
        "{related:?}"
    );
    let unrelated = act_teller(
        &world.teller,
        [BankOp::UnrelateGuaranteesAnon {
            from: guarantor,
            to: account,
        }],
    );
    assert!(
        matches!(unrelated, Err(ref e) if e.code() == "HOST_UNSUPPORTED"),
        "{unrelated:?}"
    );
    assert_eq!(edge(&world), Some((guarantor, account, 1_000)));
}

#[test]
fn deleting_an_endpoint_deletes_the_rows_of_its_edges() {
    let world = world();
    act_teller(
        &world.teller,
        [BankOp::DeleteCustomer {
            customer: world.guarantor,
        }],
    )
    .unwrap();
    // The row is gone, not left naming a deleted endpoint.
    assert_eq!(edge(&world), None);
    assert!(!guarantees(&world, world.guarantor));
}

#[test]
fn an_edit_against_an_unrelate_resolves_toward_either_side_with_its_edge() {
    for (side, kept) in [(Side::Target, false), (Side::Source, true)] {
        let world = world();
        let id = world.guarantee.id();
        let (fork, review) = diverge(
            &world.teller,
            [BankOp::SetGuaranteesCap { id, cap: 2_000 }],
            [BankOp::UnrelateGuarantees { id }],
        );
        assert!(
            review
                .conflicts()
                .iter()
                .any(|c| matches!(c, worth_query_host::Conflict::Delete { .. })),
            "{:?}",
            review.conflicts()
        );
        merge(&world.teller, fork, Some(&toward(&review, side)));
        let expected = kept.then_some((world.guarantor, world.north.account, 2_000));
        assert_eq!(edge(&world), expected, "{side:?}");
        assert_eq!(guarantees(&world, world.guarantor), kept, "{side:?}");
    }
}

#[test]
fn keeping_an_edge_edited_against_its_endpoints_delete_is_refused() {
    let world = world();
    let id = world.guarantee.id();
    let (fork, review) = diverge(
        &world.teller,
        [BankOp::DeleteCustomer {
            customer: world.guarantor,
        }],
        [BankOp::SetGuaranteesCap { id, cap: 2_000 }],
    );
    let branches = world.teller.branches();
    let keep = toward(&review, Side::Target);
    let refused = branches
        .ref_transaction()
        .unwrap()
        .land(keep.clone_merge().unwrap(), None);
    assert!(
        refused.is_err(),
        "the edge's row would outlive its endpoint"
    );
    assert_eq!(
        edge(&world),
        Some((world.guarantor, world.north.account, 2_000))
    );
    let drop = toward(&review, Side::Source);
    merge(&world.teller, fork, Some(&drop));
    assert_eq!(edge(&world), None);
    assert!(!guarantees(&world, world.guarantor));
}

#[test]
fn a_preview_lands_only_the_rewire_kept_and_judges_the_laws_on_it() {
    let world = world();
    let (id, guarantor) = (world.guarantee.id(), world.guarantor);
    let first = open_account(&world.teller, NORTH, world.hub, "first").account;
    let second = open_account(&world.teller, NORTH, world.hub, "second").account;
    let (fork, review) = diverge(
        &world.teller,
        [BankOp::RewireGuarantees {
            id,
            from: guarantor,
            to: first,
        }],
        [BankOp::RewireGuarantees {
            id,
            from: guarantor,
            to: second,
        }],
    );
    let before_pin = world.teller.pin().unwrap();
    let keep = toward(&review, Side::Source);
    let preview = {
        let mut _r = keep.clone_merge().unwrap();
        _r.refresh().unwrap();
        _r
    };
    // One guarantee per customer holds of the merged graph: the rewire
    // main made leaves as the fork's lands, and nothing else moves.
    assert!(preview.conflicts().is_empty(), "{:?}", preview.conflicts());
    let mut edges: Vec<_> = preview
        .with_candidate(|p| p.edge_diff_from(&before_pin))
        .unwrap()
        .into_iter()
        .map(|edge| {
            (
                edge.from,
                edge.to,
                edge.kind == worth_query_host::EdgeChangeKind::Added,
            )
        })
        .collect();
    let mut expected = vec![
        (guarantor.id(), first.id(), true),
        (guarantor.id(), second.id(), false),
    ];
    expected.sort();
    edges.sort();
    assert_eq!(edges, expected);
    merge(&world.teller, fork, Some(&keep));
    assert_eq!(edge(&world), Some((guarantor, first, 1_000)));
}

#[test]
fn a_merge_keeps_an_endpoints_delete_against_a_concurrent_edge_to_it() {
    let world = world();
    let (id, guarantor) = (world.guarantee.id(), world.guarantor);
    let doomed = open_account(&world.teller, NORTH, world.hub, "doomed").account;
    let (fork, review) = diverge(
        &world.teller,
        [BankOp::RewireGuarantees {
            id,
            from: guarantor,
            to: doomed,
        }],
        [BankOp::DeleteAccount { account: doomed }],
    );
    assert!(
        !review.conflicts().is_empty(),
        "the edge names a deleted end"
    );
    merge(&world.teller, fork, Some(&toward(&review, Side::Target)));
    let pin = world.teller.pin().unwrap();
    assert!(!pin.exists(doomed).unwrap());
    assert_eq!(edge(&world), None, "the edge's row left with its end");
}

#[test]
fn a_delete_after_a_rewire_in_one_action_sees_the_rewired_edge() {
    let world = world();
    let (id, owner, account) = (
        world.guarantee.id(),
        world.north.customer,
        world.north.account,
    );
    act_teller(
        &world.teller,
        [
            BankOp::RewireGuarantees {
                id,
                from: owner,
                to: account,
            },
            BankOp::DeleteCustomer {
                customer: world.guarantor,
            },
        ],
    )
    .unwrap();
    // The guarantor no longer holds the edge, so its delete leaves it.
    assert_eq!(edge(&world), Some((owner, account, 1_000)));
    assert!(guarantees(&world, owner));
}

#[test]
fn a_delete_after_an_unrelate_in_one_action_is_not_blocked_by_the_edge() {
    let world = world();
    let account = world.north.account;
    act_teller(
        &world.teller,
        [
            BankOp::UnrelateGuarantees {
                id: world.guarantee.id(),
            },
            BankOp::DeleteAccount { account },
        ],
    )
    .unwrap();
    let pin = world.teller.pin().unwrap();
    assert!(!pin.exists(account).unwrap());
    assert_eq!(edge(&world), None);
}

#[test]
fn a_delete_after_a_relate_in_one_action_takes_the_new_edges_row() {
    let world = world();
    let account = world.north.account;
    let out = act_teller(
        &world.teller,
        [
            BankOp::InScope { scope: NORTH },
            BankOp::InsertCustomer {
                name: text("brief"),
            },
            BankOp::RelateGuaranteesOnLastCustomer {
                to: account,
                cap: 5,
            },
            BankOp::DeleteLastCustomer,
        ],
    )
    .unwrap();
    let (customer, id) = (out.customers[0], out.guarantees[0].edge());
    let read = world
        .teller
        .act_ephemeral(super::program::InspectGuarantee {
            id: id.id().to_le_bytes(),
        })
        .unwrap();
    assert!(read.is_none(), "the edge's row left with its end");
    assert!(!guarantees_to(&world, customer, account));
}
