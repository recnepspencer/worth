//! A precondition on a set field compares the whole set, every member:
//! the tags an account holds, none, or a guess that misses one.

use std::collections::BTreeSet;

use worth_query_decl::BoundedString;

use super::super::fixture::text;
use super::program::{act, home, member, open_account, open_hub, Account, Teller, NORTH, TELLER};

type Tags = BTreeSet<BoundedString<16>>;

#[test]
fn a_precondition_on_a_set_holds_only_for_every_member() {
    let home = home();
    let teller = member(&home, "teller", TELLER);
    let hub = open_hub(&teller);
    let account = open_account(&teller, NORTH, hub, "north").account;
    let expect = |tags: Option<Tags>| {
        act::<Teller, _>(&teller, |w| {
            w.expect_field(account, Account::TAGS, tags.clone())?;
            w.set(account, Account::LABEL, text("checked"))
        })
    };
    expect(Some(BTreeSet::from([text("retail")]))).unwrap();
    let more = expect(Some(BTreeSet::from([text("retail"), text("zeta")])));
    assert!(more.is_err(), "a member the set lacks: {more:?}");
    let other = expect(Some(BTreeSet::from([text("zeta")])));
    assert!(other.is_err(), "another member: {other:?}");
    let none = expect(None);
    assert!(none.is_err(), "the set is not empty: {none:?}");
    act::<Teller, _>(&teller, |w| w.set(account, Account::TAGS, Tags::new())).unwrap();
    expect(Some(Tags::new())).unwrap();
    expect(None).unwrap();
}
