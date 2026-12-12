//! Sub-accounts are disclosed exactly with their account: a principal who
//! may see the account sees them, whatever the grant naming it, and one
//! who may not sees none; no grant names a sub-account itself, its account
//! never changes, and closing the account closes them.

use worth_query_decl::EntityRef;
use worth_query_host::{Ability, Error, Grant, GrantTarget, Rights};

use super::program::{
    act, decimal, home, member, open_account, open_hub, Account, Bank, SubAccount, Teller, NORTH,
    TELLER,
};
use worth_query_host::{Home, Session};

fn sub_account(teller: &Session<Bank>, parent: EntityRef<Account>) -> EntityRef<SubAccount> {
    act::<Teller, _>(teller, |w| {
        w.insert(SubAccount {
            parent,
            principal: decimal("1000"),
            interest: decimal("0"),
        })
    })
    .unwrap()
}

/// A principal holding only `Read` on `account` itself.
pub(super) fn reader_of(
    home: &Home<Bank>,
    name: &str,
    account: EntityRef<Account>,
) -> Session<Bank> {
    let session = member(home, name, &[]);
    let governance = home.governance();
    let id = governance.grant_id(format!("{name}@account").as_bytes());
    let read = Rights::of(&[Ability::Read]);
    let grant = Grant::allow(
        id,
        session.principal(),
        read,
        GrantTarget::Entity(account.id()),
    );
    governance.grant(&grant).unwrap();
    session
}

#[test]
fn a_sub_account_is_seen_by_exactly_those_who_see_its_account() {
    let home = home();
    let teller = member(&home, "teller", TELLER);
    let hub = open_hub(&teller);
    let (ada, bea) = (
        open_account(&teller, NORTH, hub, "ada"),
        open_account(&teller, NORTH, hub, "bea"),
    );
    let (of_ada, of_bea) = (
        sub_account(&teller, ada.account),
        sub_account(&teller, bea.account),
    );
    let reader = reader_of(&home, "reader", ada.account);
    let pin = reader.pin().unwrap();
    assert!(pin.exists(ada.account).unwrap());
    assert!(pin.exists(of_ada).unwrap(), "inherited through its account");
    assert!(!pin.exists(of_bea).unwrap(), "another account's");
    let listed = teller
        .pin()
        .unwrap()
        .partition::<SubAccount>(NORTH)
        .unwrap();
    assert_eq!(listed.len(), 2, "each account holds its own");
}

#[test]
fn no_grant_names_a_sub_account_and_its_account_never_changes() {
    let home = home();
    let teller = member(&home, "teller", TELLER);
    let hub = open_hub(&teller);
    let (ada, bea) = (
        open_account(&teller, NORTH, hub, "ada"),
        open_account(&teller, NORTH, hub, "bea"),
    );
    let sub = sub_account(&teller, ada.account);
    let governance = home.governance();
    let read = Rights::of(&[Ability::Read]);
    let id = governance.grant_id(b"direct");
    let direct = Grant::allow(id, teller.principal(), read, GrantTarget::Entity(sub.id()));
    assert!(governance.grant(&direct).is_err());
    let moved = act::<Teller, _>(&teller, |w| w.set(sub, SubAccount::PARENT, bea.account));
    assert!(matches!(moved, Err(Error::Unsupported { .. })), "{moved:?}");
    act::<Teller, _>(&teller, |w| w.set(sub, SubAccount::PRINCIPAL, decimal("5"))).unwrap();
}

#[test]
fn closing_an_account_closes_its_sub_accounts() {
    let home = home();
    let teller = member(&home, "teller", TELLER);
    let hub = open_hub(&teller);
    let ada = open_account(&teller, NORTH, hub, "ada");
    let sub = sub_account(&teller, ada.account);
    act::<Teller, _>(&teller, |w| w.delete(ada.account)).unwrap();
    assert!(!teller.pin().unwrap().exists(sub).unwrap());
}

#[test]
fn a_class_owner_moves_all_children_and_keeps_their_formula_dependencies() {
    use super::program::SOUTH;
    let home = home();
    let teller = member(&home, "teller", TELLER);
    let opened = open_account(&teller, NORTH, open_hub(&teller), "ada");
    let children = (0..5)
        .map(|_| sub_account(&teller, opened.account))
        .collect::<Vec<_>>();
    let refused = act::<Teller, _>(&teller, |w| w.move_scope(children[0], SOUTH));
    assert_eq!(
        refused.unwrap_err().kind(),
        worth_query_host::RefusalKind::GraphLaw
    );
    let before = teller.pin().unwrap();
    assert_eq!(before.partition::<SubAccount>(NORTH).unwrap().len(), 5);
    act::<Teller, _>(&teller, |w| {
        // The account's isolated customer reference moves in the same action.
        w.move_scope(opened.customer, SOUTH)?;
        w.move_scope(opened.account, SOUTH)?;
        w.set(opened.account, Account::RATE, decimal("0.07"))
    })
    .unwrap();
    let after = teller.pin().unwrap();
    assert!(after.partition::<Account>(NORTH).unwrap().is_empty());
    assert!(after.partition::<SubAccount>(NORTH).unwrap().is_empty());
    assert_eq!(after.partition::<Account>(SOUTH).unwrap().len(), 1);
    assert_eq!(after.partition::<SubAccount>(SOUTH).unwrap().len(), 5);
    for child in children {
        let row = after.view(child).unwrap();
        assert_eq!(row.parent, opened.account);
        assert_eq!(row.interest, decimal("70.00"));
    }
}
