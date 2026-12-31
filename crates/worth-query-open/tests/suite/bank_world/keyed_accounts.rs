//! An account opened under one key on two branches is one account: when
//! both open it alike the merge lands it once, carrying what each branch
//! hung beneath it, and when they open it unalike the merge asks only
//! about the fields they disagree on.

use std::cell::RefCell;

use worth_query_decl::{Counter, EntityRef};
use worth_query_host::{ConflictKind, Draft, Error, Side, SnapshotRead};

use super::super::fixture::text;
use super::program::{
    account, act, decimal, diverge, home, member, merge, open_hub, Account, Bank, ClearingHub,
    Customer, Dashboard, SubAccount, Teller, NORTH, TELLER,
};

/// Opens ada's customer and account under her key in the north, with
/// `region`, and hangs a sub-account of `principal` beneath it.
fn open_ada(
    w: &mut Draft<'_, Bank, Teller>,
    hub: EntityRef<ClearingHub>,
    region: &str,
    principal: &str,
) -> Result<EntityRef<SubAccount>, Error> {
    w.in_scope(NORTH);
    let owner = w.insert_keyed(b"ada", Customer { name: text("ada") })?;
    let parent = w.insert_keyed(
        b"ada",
        Account {
            region: text(region),
            ..account(owner, hub, "ada")
        },
    )?;
    let principal = decimal(principal);
    w.insert(SubAccount {
        parent,
        principal,
        interest: decimal("0"),
    })
}

fn ada() -> EntityRef<Account> {
    EntityRef::keyed(NORTH, b"ada")
}

#[test]
fn an_account_opened_alike_on_two_branches_lands_once_with_both_sub_accounts() {
    let home = home();
    let teller = member(&home, "teller", TELLER);
    let hub = open_hub(&teller);
    let subs = RefCell::new(Vec::new());
    let opened = |principal| {
        let subs = &subs;
        move |w: &mut Draft<'_, Bank, Teller>| {
            let sub = open_ada(w, hub, "north", principal)?;
            subs.borrow_mut().push(sub);
            Ok(())
        }
    };
    let (fork, review) = diverge(&teller, opened("1000"), opened("2000"));
    assert!(review.conflicts().is_empty(), "{:?}", review.conflicts());
    merge(&teller, fork, None);
    let pin = teller.pin().unwrap();
    let merged = pin.view(ada()).unwrap();
    // Two equal openings are one opening: the balance is not summed.
    assert_eq!(merged.balance, Counter::new(100));
    assert_eq!(merged.available_credit, 400);
    assert_eq!(pin.query(Dashboard).unwrap().rows().len(), 1);
    for (sub, interest) in subs.into_inner().iter().zip(["50.00", "100.00"]) {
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
        |w| open_ada(w, hub, "south", "1000").map(drop),
        |w| open_ada(w, hub, "north", "1000").map(drop),
    );
    let conflicts = review.field_conflicts();
    let fields: Vec<_> = conflicts.iter().map(|c| (c.entity, c.field)).collect();
    assert_eq!(fields, [(ada().id(), "region")], "{conflicts:?}");
    let kinds: Vec<_> = review.conflicts().iter().map(|c| c.kind()).collect();
    assert_eq!(kinds, [ConflictKind::BothModified]);
    let mut resolutions = review.clone();
    assert_eq!(conflicts[0].is(Account::REGION), Some(ada()));
    resolutions.choose(&conflicts[0], Side::Source).unwrap();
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
        move |w: &mut Draft<'_, Bank, Teller>| {
            w.in_scope(NORTH);
            let owner = w.insert_keyed(b"ada", Customer { name: text("ada") })?;
            let balance = Counter::new(balance);
            w.insert_keyed(
                b"ada",
                Account {
                    balance,
                    ..account(owner, hub, "ada")
                },
            )?;
            Ok(())
        }
    };
    let (fork, review) = diverge(&teller, opened(200), opened(100));
    // No common opening says which deposits one balance repeats of the
    // other's, so neither the sum nor either side is taken unasked.
    let conflicts = review.field_conflicts();
    let fields: Vec<_> = conflicts.iter().map(|c| (c.entity, c.field)).collect();
    assert_eq!(fields, [(ada().id(), "balance")], "{conflicts:?}");
    let kinds: Vec<_> = review.conflicts().iter().map(|c| c.kind()).collect();
    assert_eq!(kinds, [ConflictKind::BothModified]);
    let mut resolutions = review.clone();
    assert_eq!(conflicts[0].is(Account::BALANCE), Some(ada()));
    resolutions.choose(&conflicts[0], Side::Source).unwrap();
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
        act::<Teller, _>(&teller, |w| {
            w.in_scope(NORTH);
            let owner = w.insert_keyed(b"bea", Customer { name: text("bea") })?;
            w.insert_keyed(
                b"bea",
                Account {
                    credit_limit,
                    ..account(owner, hub, "bea")
                },
            )
        })
    };
    let refused = open(-1);
    assert!(
        matches!(&refused, Err(e) if e.invariant().is_some_and(|v| v.rule() == "bank.credit_floor")),
        "{refused:?}"
    );
    let bea = open(500).unwrap();
    assert_eq!(bea, EntityRef::keyed(NORTH, b"bea"));
    let sub = || SubAccount {
        parent: bea,
        principal: decimal("1"),
        interest: decimal("0"),
    };
    let keyed_sub = act::<Teller, _>(&teller, |w| w.insert_keyed(b"sub", sub()));
    assert!(
        matches!(keyed_sub.as_ref().map_err(worth_query_runtime::error_inner), Err(worth_query_runtime::ErrorInner::Relational(inner))
            if matches!(**inner, worth_relational::Error::Schema(_))),
        "{keyed_sub:?}"
    );
    let child = act::<Teller, _>(&teller, |w| w.insert_child(bea, b"sub", sub())).unwrap();
    assert_eq!(teller.pin().unwrap().row(child).unwrap().parent, bea);
}
