//! A writer can predict a posting's identity without authority to see it.
use super::*;
use crate::suite::fixture::TextKey;
use worth_query_decl::{lowering::WorthEntity, Rights};
use worth_query_host::{Grant, GrantTarget, Session};

struct Accounts {
    owner: Session<Ledger>,
    supplier: Session<Ledger>,
    local: EntityRef<Entry>,
    other: EntityRef<Account>,
    target: EntityRef<Entry>,
}

impl Accounts {
    fn new(home: &Home<Ledger>) -> Self {
        let owner = home.session(principal(home, "owner", EDITOR)).unwrap();
        let (_, local) = owner.act(ActFillGap {}).unwrap();
        let other = owner
            .act(Write::one(LedgerOp::InsertAccount { number: 2 }))
            .unwrap()
            .accounts[0];
        let who = principal(home, "supplier", EDITOR);
        let deny = Grant::deny(
            worth_query_host::grant_named(b"other account"),
            who,
            Rights::of(VIEWER),
            GrantTarget::Entity(other.id()),
        );
        home.govern(|tx| tx.grant(&deny)).unwrap();
        let supplier = home.session(who).unwrap();
        let key = TextKey::new("opening").encode_key().unwrap();
        let id =
            worth_relational::class_child_id(Entry::ENTITY.table(), other.id(), key.as_bytes());
        Self {
            owner,
            supplier,
            local,
            other,
            target: EntityRef::new(id).unwrap(),
        }
    }

    fn insert(&self) -> Result<EntityRef<Entry>, Error> {
        self.owner
            .act(Write::one(LedgerOp::KeyedPosting {
                account: self.other,
            }))
            .map(|out| out.entries[0])
    }

    fn carry(&self) -> Result<(), Error> {
        self.supplier.act(SetEntryCarry {
            row: self.local,
            value: Some(self.target),
        })
    }
}

#[test]
fn weak_reference_refuses_hidden_and_unborn_targets_identically() {
    let attempt = |present| {
        let home = open(&RamDisk::new(), 1);
        let a = Accounts::new(&home);
        if present {
            assert_eq!(a.insert().unwrap(), a.target);
        }
        let pin = a.supplier.pin().unwrap();
        assert!(!pin.exists(a.target).unwrap());
        assert!(pin.exists(a.local).unwrap());
        let result = a.carry();
        let after = a.supplier.pin().unwrap();
        (
            result.map_err(|err| (err.code(), err.to_string())),
            after.commit() == pin.commit(),
        )
    };
    let hidden = attempt(true);
    let missing = attempt(false);
    assert_eq!(hidden, missing);
    assert_eq!(hidden.0.unwrap_err().0, "HOST_NOT_FOUND");
    assert!(hidden.1);
}

#[test]
fn future_key_cannot_block_another_owners_insert() {
    let home = open(&RamDisk::new(), 1);
    let a = Accounts::new(&home);
    let planted = a.carry();
    let inserted = a.insert();
    assert!(
        inserted.is_ok(),
        "write {planted:?}, subsequent insert {inserted:?}"
    );
    assert_eq!(inserted.unwrap(), a.target);
    assert_eq!(planted.unwrap_err().code(), "HOST_NOT_FOUND");
    assert_eq!(
        a.supplier.pin().unwrap().output::<Posted>(a.local).unwrap(),
        Some(2)
    );
}

#[test]
fn stored_carry_can_outlive_its_target_and_be_cleared() {
    let home = open(&RamDisk::new(), 1);
    let owner = home.session(principal(&home, "owner", EDITOR)).unwrap();
    let (_, first, last) = owner.act(ActEdits {}).unwrap();
    let balance = || owner.pin().unwrap().output::<Posted>(last).unwrap();
    assert_eq!(balance(), Some(6));
    owner
        .act(Write::one(LedgerOp::DeleteEntry { entry: first }))
        .unwrap();
    assert_eq!(balance(), Some(4));
    owner
        .act(SetEntryAmount {
            row: last,
            value: 7,
        })
        .unwrap();
    assert_eq!(balance(), Some(7));
    owner
        .act(SetEntryCarry {
            row: last,
            value: None,
        })
        .unwrap();
    assert_eq!(balance(), Some(7));
}
