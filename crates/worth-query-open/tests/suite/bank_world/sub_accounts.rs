//! Sub-accounts are disclosed exactly with their account: a principal who
//! may see the account sees them, whatever the grant naming it, and one
//! who may not sees none; no grant names a sub-account itself, its account
//! never changes, and closing the account closes them.

use worth_query_decl::{Ability, EntityRef, Rights};
use worth_query_host::{Frame, Grant, GrantTarget, SnapshotRead};
use worth_query_ops::ClassOwner;
use worth_query_ops::PinnedSnapshotOpsExt;
use worth_query_ops::{OpsReadExt, OpsSessionExt};

use super::program::{
    act_teller, decimal, home, member, open_account, open_hub, Account, Bank, BankOp, SubAccount,
    NORTH, TELLER,
};
use worth_query_host::{Home, Session};

fn sub_account(teller: &Session<Bank>, parent: EntityRef<Account>) -> EntityRef<SubAccount> {
    act_teller(
        teller,
        [BankOp::InsertSubAccount {
            parent,
            principal: decimal("1000"),
        }],
    )
    .unwrap()
    .subs[0]
}

/// A principal holding only `Read` on `account` itself.
pub(super) fn reader_of(
    home: &Home<Bank>,
    name: &str,
    account: EntityRef<Account>,
) -> Session<Bank> {
    let session = member(home, name, &[]);
    let id = worth_query_host::grant_named(format!("{name}@account").as_bytes());
    let read = Rights::of(&[Ability::Read]);
    let grant = Grant::allow(
        id,
        session.principal(),
        read,
        GrantTarget::Entity(account.id()),
    );
    home.govern(|tx| tx.grant(&grant)).unwrap();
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
    let read = Rights::of(&[Ability::Read]);
    let id = worth_query_host::grant_named(b"direct");
    let direct = Grant::allow(id, teller.principal(), read, GrantTarget::Entity(sub.id()));
    assert!(home.govern(|tx| tx.grant(&direct)).is_err());
    let moved = act_teller(
        &teller,
        [BankOp::SetSubAccountParent {
            sub,
            parent: bea.account,
        }],
    );
    assert!(
        matches!(moved, Err(ref e) if e.code() == "HOST_UNSUPPORTED"),
        "{moved:?}"
    );
    act_teller(
        &teller,
        [BankOp::SetSubAccountPrincipal {
            sub,
            principal: decimal("5"),
        }],
    )
    .unwrap();
}

#[test]
fn closing_an_account_closes_its_sub_accounts() {
    let home = home();
    let teller = member(&home, "teller", TELLER);
    let hub = open_hub(&teller);
    let ada = open_account(&teller, NORTH, hub, "ada");
    let sub = sub_account(&teller, ada.account);
    act_teller(
        &teller,
        [BankOp::DeleteAccount {
            account: ada.account,
        }],
    )
    .unwrap();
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
    let refused = act_teller(
        &teller,
        [BankOp::MoveSubAccountScope {
            sub: children[0],
            scope: SOUTH,
        }],
    );
    assert_eq!(
        refused.unwrap_err().kind(),
        worth_query_host::RefusalKind::GraphLaw
    );
    let before = teller.pin().unwrap();
    assert_eq!(before.partition::<SubAccount>(NORTH).unwrap().len(), 5);
    act_teller(
        &teller,
        [
            // The account's isolated customer reference moves in the same action.
            BankOp::MoveCustomerScope {
                customer: opened.customer,
                scope: SOUTH,
            },
            BankOp::MoveAccountScope {
                account: opened.account,
                scope: SOUTH,
            },
            BankOp::SetAccountRate {
                account: opened.account,
                rate: decimal("0.07"),
            },
        ],
    )
    .unwrap();
    let after = teller.pin().unwrap();
    assert!(after.partition::<Account>(NORTH).unwrap().is_empty());
    assert!(after.partition::<SubAccount>(NORTH).unwrap().is_empty());
    assert_eq!(after.partition::<Account>(SOUTH).unwrap().len(), 1);
    assert_eq!(after.partition::<SubAccount>(SOUTH).unwrap().len(), 5);
    let moved = after.diff_from(&before).unwrap();
    for child in children {
        let change = moved.iter().find(|row| row.entity == child.id()).unwrap();
        let owner = Some(ClassOwner::OwnedBy(opened.account.id()));
        assert_eq!((change.before_owner, change.after_owner), (owner, owner));
        let row = after.view(child).unwrap();
        assert_eq!(row.parent, opened.account);
        assert_eq!(row.interest, decimal("70.00"));
    }
}

#[test]
fn class_owners_follow_the_disclosed_side_of_snapshots_and_live_changes() {
    let home = home();
    let teller = member(&home, "teller", TELLER);
    let before = teller.pin().unwrap();
    let hub = open_hub(&teller);
    let account = open_account(&teller, NORTH, hub, "ada").account;
    let child = sub_account(&teller, account);
    let present = teller.pin().unwrap();
    let root = account.id();
    assert_eq!(present.class_owner(root).unwrap(), ClassOwner::Root(root));
    assert_eq!(
        present.class_owner(child.id()).unwrap(),
        ClassOwner::OwnedBy(root)
    );
    assert_eq!(
        present.class_owner(hub.id()).unwrap(),
        ClassOwner::Unclassed
    );
    let inserted = present.diff_from(&before).unwrap();
    let mut stream = teller.changes().unwrap();
    act_teller(
        &teller,
        [BankOp::SetSubAccountPrincipal {
            sub: child,
            principal: decimal("25"),
        }],
    )
    .unwrap();
    let updated = teller.pin().unwrap().diff_from(&present).unwrap();
    assert_eq!(updated.len(), 1);
    assert_eq!(
        (updated[0].before_owner, updated[0].after_owner),
        (
            Some(ClassOwner::OwnedBy(root)),
            Some(ClassOwner::OwnedBy(root))
        )
    );
    assert_eq!(stream.poll().unwrap(), Frame::Delta(updated));
    act_teller(&teller, [BankOp::DeleteAccount { account }]).unwrap();
    let after = teller.pin().unwrap();
    let removed = after.diff_from(&present).unwrap();
    for id in [root, child.id()] {
        let added = inserted.iter().find(|row| row.entity == id).unwrap();
        let gone = removed.iter().find(|row| row.entity == id).unwrap();
        let owner = Some(match id == root {
            true => ClassOwner::Root(root),
            false => ClassOwner::OwnedBy(root),
        });
        assert_eq!((added.before_owner, added.after_owner), (None, owner));
        assert_eq!((gone.before_owner, gone.after_owner), (owner, None));
        assert_eq!(after.class_owner(id).unwrap(), ClassOwner::Undisclosed);
    }
}

#[test]
fn hidden_classes_and_absent_classes_give_the_same_viewer_answers() {
    let home = home();
    let teller = member(&home, "teller", TELLER);
    let hub = open_hub(&teller);
    let shown = open_account(&teller, NORTH, hub, "ada").account;
    let reader = reader_of(&home, "reader", shown);
    let absent = reader.pin().unwrap();
    let mut stream = reader.changes().unwrap();
    let hidden = open_account(&teller, NORTH, hub, "bea").account;
    let child = sub_account(&teller, hidden);
    let concealed = reader.pin().unwrap();
    for id in [hidden.id(), child.id()] {
        assert_eq!(absent.class_owner(id).unwrap(), ClassOwner::Undisclosed);
        assert_eq!(
            concealed.class_owner(id).unwrap(),
            absent.class_owner(id).unwrap()
        );
    }
    assert_eq!(stream.poll().unwrap(), Frame::Quiet);
    let visible = sub_account(&teller, shown);
    let now = reader.pin().unwrap();
    let changes = now.diff_from(&absent).unwrap();
    assert_eq!(changes, now.diff_from(&concealed).unwrap());
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].entity, visible.id());
    assert_eq!(
        changes[0].after_owner,
        Some(ClassOwner::OwnedBy(shown.id()))
    );
    home.govern(|tx| {
        tx.revoke(
            GrantTarget::Entity(shown.id()),
            worth_query_host::grant_named(b"reader@account"),
        )
    })
    .unwrap();
    assert_eq!(
        now.class_owner(visible.id()).unwrap(),
        ClassOwner::Undisclosed
    );
    assert!(now.diff_from(&absent).unwrap().is_empty());
}
