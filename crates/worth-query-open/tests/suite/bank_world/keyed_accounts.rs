//! An account opened under one key on two branches is one account: when
//! both open it alike the merge lands it once, carrying what each branch
//! hung beneath it, and when they open it unalike the merge asks only
//! about the fields they disagree on.

use worth_query_decl::{Counter, EntityRef};
use worth_query_host::{Side, SnapshotRead};

use super::super::fixture::{text, TextKey};
use super::program::{
    act_teller, decimal, diverge, home, member, merge, open_hub, Account, BankOp, ClearingHub,
    Dashboard, NORTH, TELLER,
};

fn open_ada_ops(hub: EntityRef<ClearingHub>, region: &str, principal: &str) -> Vec<BankOp> {
    vec![
        BankOp::InScope { scope: NORTH },
        BankOp::InsertCustomerKeyed {
            key: text("ada"),
            name: text("ada"),
        },
        BankOp::InsertAccountOnLastCustomer {
            hub,
            label: text("ada"),
            region: text(region),
            balance: 100,
            credit_limit: 500,
            keyed: Some(text("ada")),
        },
        BankOp::InsertSubAccountOnLastAccount {
            principal: decimal(principal),
        },
    ]
}

fn ada() -> EntityRef<Account> {
    EntityRef::keyed(NORTH, &TextKey::new("ada")).unwrap()
}

#[test]
fn an_account_opened_alike_on_two_branches_lands_once_with_both_sub_accounts() {
    let home = home();
    let teller = member(&home, "teller", TELLER);
    let hub = open_hub(&teller);
    let fork = teller.branches().create("fork").unwrap();
    teller.branches().switch(fork).unwrap();
    let sub1 = act_teller(&teller, open_ada_ops(hub, "north", "1000"))
        .unwrap()
        .subs[0];
    teller.branches().switch(worth_query_host::MAIN).unwrap();
    let sub2 = act_teller(&teller, open_ada_ops(hub, "north", "2000"))
        .unwrap()
        .subs[0];
    let review = teller
        .branches()
        .review(worth_query_host::ReviewTarget::Merge(fork))
        .unwrap();
    assert!(review.conflicts().is_empty(), "{:?}", review.conflicts());
    merge(&teller, fork, None);
    let pin = teller.pin().unwrap();
    let merged = pin.view(ada()).unwrap();
    // Two equal openings are one opening: the balance is not summed.
    assert_eq!(merged.balance, Counter::new(100));
    assert_eq!(merged.available_credit, 400);
    assert_eq!(pin.query(Dashboard).unwrap().rows().len(), 1);
    for (sub, interest) in [sub1, sub2].iter().zip(["50.00", "100.00"]) {
        let sub = pin.view(*sub).unwrap();
        assert_eq!((sub.parent, sub.interest), (ada(), decimal(interest)));
    }
}

#[test]
fn an_account_opened_unalike_on_two_branches_asks_only_about_its_disagreement() {
    let home = home();
    let teller = member(&home, "teller", TELLER);
    let hub = open_hub(&teller);
    let (fork, review) = diverge(
        &teller,
        open_ada_ops(hub, "south", "1000"),
        open_ada_ops(hub, "north", "1000"),
    );
    let conflicts = review.conflicts();
    assert_eq!(conflicts.len(), 1, "{conflicts:?}");
    let mut resolutions = review.clone_merge().unwrap();
    assert_eq!(conflicts[0].matches_field(Account::REGION), Some(ada()));
    resolutions.resolve(&conflicts[0], Side::Source).unwrap();
    merge(&teller, fork, Some(&resolutions));
    let merged = teller.pin().unwrap().view(ada()).unwrap();
    assert_eq!(
        (merged.region, merged.balance),
        (text("south"), Counter::new(100))
    );
}

#[test]
fn an_account_opened_on_two_branches_with_unequal_balances_asks_which_balance_stands() {
    let home = home();
    let teller = member(&home, "teller", TELLER);
    let hub = open_hub(&teller);
    let opened = |balance| {
        vec![
            BankOp::InScope { scope: NORTH },
            BankOp::InsertCustomerKeyed {
                key: text("ada"),
                name: text("ada"),
            },
            BankOp::InsertAccountOnLastCustomer {
                hub,
                label: text("ada"),
                region: text("north"),
                balance,
                credit_limit: 500,
                keyed: Some(text("ada")),
            },
        ]
    };
    let (fork, review) = diverge(&teller, opened(200), opened(100));
    // No common opening says which deposits one balance repeats of the
    // other's, so neither the sum nor either side is taken unasked.
    let conflicts = review.conflicts();
    assert_eq!(conflicts.len(), 1, "{conflicts:?}");
    let mut resolutions = review.clone_merge().unwrap();
    assert_eq!(conflicts[0].matches_field(Account::BALANCE), Some(ada()));
    resolutions.resolve(&conflicts[0], Side::Source).unwrap();
    merge(&teller, fork, Some(&resolutions));
    let merged = teller.pin().unwrap().view(ada()).unwrap();
    assert_eq!(
        (merged.balance, merged.available_credit),
        (Counter::new(200), 300)
    );
}

#[test]
fn a_keyed_account_meets_its_invariant_and_its_sub_accounts_require_owner_keys() {
    let home = home();
    let teller = member(&home, "teller", TELLER);
    let hub = open_hub(&teller);
    let open = |credit_limit| {
        act_teller(
            &teller,
            [
                BankOp::InScope { scope: NORTH },
                BankOp::InsertCustomerKeyed {
                    key: text("bea"),
                    name: text("bea"),
                },
                BankOp::InsertAccountOnLastCustomer {
                    hub,
                    label: text("bea"),
                    region: text("north"),
                    balance: 100,
                    credit_limit,
                    keyed: Some(text("bea")),
                },
            ],
        )
        .map(|out| out.accounts[0])
    };
    let refused = open(-1);
    assert!(
        matches!(&refused, Err(e) if e.invariant().is_some_and(|v| v.rule() == "bank.credit_floor")),
        "{refused:?}"
    );
    let bea = open(500).unwrap();
    assert_eq!(bea, EntityRef::keyed(NORTH, &TextKey::new("bea")).unwrap());
    let keyed_sub = act_teller(
        &teller,
        [BankOp::InsertSubAccountKeyed {
            key: worth_query_decl::BoundedString::new("sub").unwrap(),
            parent: bea,
            principal: decimal("1"),
        }],
    );
    assert!(
        matches!(keyed_sub.as_ref().map_err(worth_query_runtime::error_inner), Err(worth_query_runtime::ErrorInner::Relational(inner))
            if matches!(**inner, worth_relational::Error::Schema(_))),
        "{keyed_sub:?}"
    );
    let child = act_teller(
        &teller,
        [BankOp::InsertSubAccountChild {
            key: worth_query_decl::BoundedString::new("sub").unwrap(),
            parent: bea,
            principal: decimal("1"),
        }],
    )
    .unwrap()
    .subs[0];
    assert_eq!(teller.pin().unwrap().row(child).unwrap().parent, bea);
}
