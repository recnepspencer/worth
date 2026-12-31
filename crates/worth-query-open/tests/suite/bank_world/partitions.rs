//! Each bank's accounts are partition-isolated: an account may name only
//! a customer of its own bank, whether it is opened that way or later
//! moved there, singly or in a set of signers, and never one the branch no
//! longer holds (nor may the branch delete one an account still names), while its declared cross-partition clearing hub lives in a
//! partition of its own. A partition's rows are placed in one cluster and
//! read back by one scan of it.

use std::collections::BTreeSet;
use worth_query_host::SnapshotRead;
use worth_query_ops::OpsReadExt;

use super::super::fixture::text;
use super::program::{
    act_teller, home, member, open_account, open_hub, Account, BankOp, NORTH, SOUTH, TELLER,
};

#[test]
fn an_account_naming_another_partitions_customer_is_refused() {
    let home = home();
    let teller = member(&home, "teller", TELLER);
    let hub = open_hub(&teller);
    let north = open_account(&teller, NORTH, hub, "north");
    let refused = act_teller(
        &teller,
        [
            BankOp::InScope { scope: SOUTH },
            BankOp::InsertAccount {
                owner: north.customer,
                hub,
                label: text("stray"),
            },
        ],
    );
    assert!(
        matches!(refused, Err(ref e) if e.code().starts_with("REL_")),
        "{refused:?}"
    );
    let south = open_account(&teller, SOUTH, hub, "south");
    let moved = act_teller(
        &teller,
        [BankOp::SetAccountOwner {
            account: south.account,
            owner: north.customer,
        }],
    );
    assert!(
        matches!(moved, Err(ref e) if e.code().starts_with("REL_")),
        "{moved:?}"
    );
    let pin = teller.pin().unwrap();
    assert_eq!(pin.view(south.account).unwrap().owner, south.customer);
}

#[test]
fn a_declared_cross_partition_reference_is_lawful() {
    let home = home();
    let teller = member(&home, "teller", TELLER);
    let hub = open_hub(&teller);
    let north = open_account(&teller, NORTH, hub, "north");
    let other = open_hub(&teller);
    act_teller(
        &teller,
        [BankOp::SetAccountHub {
            account: north.account,
            hub: other,
        }],
    )
    .unwrap();
    let pin = teller.pin().unwrap();
    assert_eq!(pin.view(north.account).unwrap().clearing_hub, other);
}

#[test]
fn a_partition_read_answers_exactly_its_own_rows() {
    let home = home();
    let teller = member(&home, "teller", TELLER);
    let hub = open_hub(&teller);
    let first = open_account(&teller, NORTH, hub, "north one").account;
    let south = open_account(&teller, SOUTH, hub, "south").account;
    let second = open_account(&teller, NORTH, hub, "north two").account;
    let pin = teller.pin().unwrap();
    let north: Vec<_> = (pin.partition::<Account>(NORTH).unwrap().iter())
        .map(|row| row.entity())
        .collect();
    let mut expected = vec![first.id(), second.id()];
    expected.sort();
    assert_eq!(north, expected);
    let labels: Vec<_> = (pin.partition::<Account>(SOUTH).unwrap().iter())
        .map(|row| row.entity())
        .collect();
    assert_eq!(labels, vec![south.id()]);
    assert_eq!(pin.view(south).unwrap().label, text("south"));
}

#[test]
fn a_signer_from_another_partition_is_refused() {
    let home = home();
    let teller = member(&home, "teller", TELLER);
    let hub = open_hub(&teller);
    let north = open_account(&teller, NORTH, hub, "north");
    let south = open_account(&teller, SOUTH, hub, "south");
    let signers = BTreeSet::from([south.customer, north.customer]);
    let refused = act_teller(
        &teller,
        [BankOp::SetAccountSigners {
            account: south.account,
            signers,
        }],
    );
    assert!(
        matches!(refused, Err(ref e) if e.code().starts_with("REL_")),
        "{refused:?}"
    );
    let pin = teller.pin().unwrap();
    let kept = pin.view(south.account).unwrap().signers;
    assert_eq!(kept, BTreeSet::from([south.customer]));
}

#[test]
fn an_account_naming_a_deleted_customer_is_refused() {
    let home = home();
    let teller = member(&home, "teller", TELLER);
    let hub = open_hub(&teller);
    let north = open_account(&teller, NORTH, hub, "north");
    let gone = act_teller(
        &teller,
        [
            BankOp::InScope { scope: NORTH },
            BankOp::InsertCustomer { name: text("gone") },
        ],
    )
    .unwrap()
    .customers[0];
    act_teller(&teller, [BankOp::DeleteCustomer { customer: gone }]).unwrap();
    let refused = act_teller(
        &teller,
        [BankOp::SetAccountOwner {
            account: north.account,
            owner: gone,
        }],
    );
    assert!(
        matches!(refused, Err(ref e) if e.code().starts_with("REL_")),
        "{refused:?}"
    );
}

#[test]
fn deleting_a_customer_an_account_still_names_is_refused() {
    let home = home();
    let teller = member(&home, "teller", TELLER);
    let hub = open_hub(&teller);
    let north = open_account(&teller, NORTH, hub, "north");
    let refused = act_teller(
        &teller,
        [BankOp::DeleteCustomer {
            customer: north.customer,
        }],
    );
    assert!(
        matches!(refused, Err(ref e) if e.code().starts_with("REL_")),
        "{refused:?}"
    );
    let pin = teller.pin().unwrap();
    assert_eq!(pin.view(north.account).unwrap().owner, north.customer);
}
