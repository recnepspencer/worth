//! Executable conformance with `ClassOwnerProjection.lean`: each of its
//! `ownerCases` is realized on a bank home for a reader of the north
//! partition, and the owners production's snapshot diff names must be
//! the ones `owner_vector` proves.

use worth_query_decl::{EntityId, EntityRef, ScopeKey};
use worth_query_host::Session;
use worth_query_ops::ClassOwner;
use worth_query_ops::OpsReadExt;

use super::owner_sides::{child, north_reader};
use super::program::{
    act_teller, decimal, member, open_account, open_hub, Bank, BankOp, Customer, Opened,
    SubAccount, NORTH, SOUTH, TELLER,
};
use crate::suite::fixture::text;
use crate::suite::lean_vectors::{definition, items, vector};

const LEAN: &str =
    include_str!("../../../../../proofs/lean/HostSoundness/ClassOwnerProjection.lean");

/// The row a case follows: a lone customer, an account, or a sub-account
/// with the account owning it.
enum Placed {
    Unclassed(EntityRef<Customer>),
    Root(Opened),
    Child(Opened, EntityRef<SubAccount>),
}

impl Placed {
    fn row(&self) -> EntityId {
        match self {
            Self::Unclassed(customer) => customer.id(),
            Self::Root(opened) => opened.account.id(),
            Self::Child(_, child) => child.id(),
        }
    }

    fn account(&self) -> Option<EntityId> {
        match self {
            Self::Unclassed(_) => None,
            Self::Root(opened) | Self::Child(opened, _) => Some(opened.account.id()),
        }
    }
}

fn scope(readable: bool) -> ScopeKey {
    if readable {
        NORTH
    } else {
        SOUTH
    }
}

/// A row of `kind` placed where `readable` says.
fn place(teller: &Session<Bank>, kind: &str, readable: bool) -> Placed {
    let hub = open_hub(teller);
    let opened = || open_account(teller, scope(readable), hub, "eve");
    match kind {
        ".unclassed" => Placed::Unclassed(
            act_teller(
                teller,
                [
                    BankOp::InScope {
                        scope: scope(readable),
                    },
                    BankOp::InsertCustomer { name: text("dee") },
                ],
            )
            .unwrap()
            .customers[0],
        ),
        ".root" => Placed::Root(opened()),
        ".child" => {
            let opened = opened();
            let sub = child(teller, opened.account);
            Placed::Child(opened, sub)
        }
        other => panic!("unmodelled kind {other}"),
    }
}

/// Moves the case's row, with whatever must move with it, to `to`.
fn relocate(teller: &Session<Bank>, placed: &Placed, to: ScopeKey) {
    let ops = match placed {
        Placed::Unclassed(customer) => vec![BankOp::MoveCustomerScope {
            customer: *customer,
            scope: to,
        }],
        Placed::Root(opened) | Placed::Child(opened, _) => vec![
            BankOp::MoveCustomerScope {
                customer: opened.customer,
                scope: to,
            },
            BankOp::MoveAccountScope {
                account: opened.account,
                scope: to,
            },
        ],
    };
    act_teller(teller, ops).unwrap();
}

fn edit(teller: &Session<Bank>, placed: &Placed) {
    let op = match placed {
        Placed::Unclassed(customer) => BankOp::SetCustomerName {
            customer: *customer,
            name: text("dot"),
        },
        Placed::Root(opened) => BankOp::SetAccountLabel {
            account: opened.account,
            label: text("eva"),
        },
        Placed::Child(_, sub) => BankOp::SetSubAccountPrincipal {
            sub: *sub,
            principal: decimal("7"),
        },
    };
    act_teller(teller, [op]).unwrap();
}

fn remove(teller: &Session<Bank>, placed: &Placed) {
    let op = match placed {
        Placed::Unclassed(customer) => BankOp::DeleteCustomer {
            customer: *customer,
        },
        Placed::Root(opened) => BankOp::DeleteAccount {
            account: opened.account,
        },
        Placed::Child(_, sub) => BankOp::DeleteSubAccount { sub: *sub },
    };
    act_teller(teller, [op]).unwrap();
}

/// An owner as the Lean vector writes it, row 0 the case's row and row 1
/// its account.
fn lean(owner: Option<ClassOwner>, placed: &Placed) -> String {
    let id = |id| match id {
        id if id == placed.row() => "0",
        id if Some(id) == placed.account() => "1",
        _ => "?",
    };
    match owner {
        None => "none".to_owned(),
        Some(ClassOwner::Root(of)) => format!("some (.root {})", id(of)),
        Some(ClassOwner::OwnedBy(of)) => format!("some (.ownedBy {})", id(of)),
        Some(ClassOwner::Unclassed) => "some .unclassed".to_owned(),
        Some(ClassOwner::Undisclosed) => "some .undisclosed".to_owned(),
    }
}

/// Realizes one `(kind, present before, readable before, present after,
/// readable after)` case and answers its owners as the vector writes them.
fn replay(case: &[&str]) -> [String; 2] {
    let [kind, pb, rb, pa, ra] = [case[0], case[1], case[2], case[3], case[4]];
    let flag = |text: &str| text == "true";
    let home = super::program::home();
    let teller = member(&home, "teller", TELLER);
    let reader = north_reader(&home);
    let early = flag(pb).then(|| place(&teller, kind, flag(rb)));
    let before = reader.pin().unwrap();
    let placed = match (early, flag(pa)) {
        (None, true) => place(&teller, kind, flag(ra)),
        (Some(placed), true) if rb == ra => {
            edit(&teller, &placed);
            placed
        }
        (Some(placed), true) => {
            relocate(&teller, &placed, scope(flag(ra)));
            placed
        }
        (Some(placed), false) => {
            remove(&teller, &placed);
            placed
        }
        (None, false) => panic!("a case changes its row"),
    };
    let changes = reader.pin().unwrap().diff_from(&before).unwrap();
    let change = changes.iter().find(|change| change.entity == placed.row());
    let (b, a) = change.map_or((None, None), |c| (c.before_owner, c.after_owner));
    [lean(b, &placed), lean(a, &placed)]
}

#[test]
fn production_owners_match_the_lean_owner_vector() {
    let cases = items(definition(LEAN, "ownerCases"));
    let expected = items(vector(LEAN, "owner_vector"));
    assert!(!cases.is_empty());
    assert_eq!(cases.len(), expected.len(), "one outcome per case");
    for (case, owners) in cases.into_iter().zip(expected) {
        let want = items(owners);
        assert_eq!(replay(&items(case)), [want[0], want[1]], "{case}");
    }
}
