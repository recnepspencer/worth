//! A precondition on a set field compares the whole set, every member:
//! the tags an account holds, none, or a guess that misses one. A set a
//! merge assembled holds its members in the one order every writer
//! stores, so the same set expected or written again matches it.

use std::collections::BTreeSet;
use worth_query_host::SnapshotRead;

use worth_query_decl::BoundedString;

use super::super::fixture::text;
use super::program::{
    act_teller, diverge, home, member, merge, open_account, open_hub, BankOp, NORTH, TELLER,
};

type Tags = BTreeSet<BoundedString<16>>;

#[test]
fn a_precondition_on_a_set_holds_only_for_every_member() {
    let home = home();
    let teller = member(&home, "teller", TELLER);
    let hub = open_hub(&teller);
    let account = open_account(&teller, NORTH, hub, "north").account;
    let expect = |tags: Option<Tags>| {
        act_teller(
            &teller,
            [
                BankOp::ExpectAccountTags { account, tags },
                BankOp::SetAccountLabel {
                    account,
                    label: text("checked"),
                },
            ],
        )
    };
    expect(Some(BTreeSet::from([text("retail")]))).unwrap();
    let more = expect(Some(BTreeSet::from([text("retail"), text("zeta")])));
    assert!(more.is_err(), "a member the set lacks: {more:?}");
    let other = expect(Some(BTreeSet::from([text("zeta")])));
    assert!(other.is_err(), "another member: {other:?}");
    let none = expect(None);
    assert!(none.is_err(), "the set is not empty: {none:?}");
    act_teller(
        &teller,
        [BankOp::SetAccountTags {
            account,
            tags: Tags::new(),
        }],
    )
    .unwrap();
    expect(Some(Tags::new())).unwrap();
    expect(None).unwrap();
}

#[test]
fn a_merged_set_matches_the_same_set_expected_or_written_again() {
    let home = home();
    let teller = member(&home, "teller", TELLER);
    let hub = open_hub(&teller);
    let account = open_account(&teller, NORTH, hub, "north").account;
    let (fork, review) = diverge(
        &teller,
        [BankOp::SetAccountTags {
            account,
            tags: Tags::from([text("retail"), text("zeta")]),
        }],
        [BankOp::SetAccountTags {
            account,
            tags: Tags::from([text("mid"), text("retail")]),
        }],
    );
    assert!(review.conflicts().is_empty(), "{:?}", review.conflicts());
    merge(&teller, fork, None);
    let pin = teller.pin().unwrap();
    let read = pin.view(account).unwrap().tags;
    assert_eq!(
        read,
        Tags::from([text("mid"), text("retail"), text("zeta")])
    );
    let stamp = pin.stamp(account).unwrap();
    drop(pin);
    act_teller(
        &teller,
        [
            BankOp::ExpectAccountTags {
                account,
                tags: Some(read.clone()),
            },
            BankOp::SetAccountTags {
                account,
                tags: read,
            },
        ],
    )
    .expect("the merged set is the set read");
    let rewritten = teller.pin().unwrap().stamp(account).unwrap();
    assert_eq!(
        rewritten, stamp,
        "the same set written again changes nothing"
    );
}
