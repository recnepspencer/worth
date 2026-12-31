//! An owned record opens only inside an action that declares it, by
//! `reads(..)` or by `writes(..)`: a session is refused it before anything
//! is read, whatever rights it holds. A record without `access` stays
//! readable by every session holding `Read`. That an action declaring
//! neither does not compile is the `undeclared_owned_record` fence.

use worth_query_decl::{
    lowering::RecordAccess, worth_program, BoundedString, BranchAuthorization, RebacPolicy, Value,
    WorthAction, WorthRecord,
};
use worth_query_host::{Acted, Home, Run, Session};
use worth_query_open::{RamDisk, RamMedia};
use worth_query_ops::OpsSessionExt;

use super::fixture::{config, principal, text, EDITOR};

#[derive(Debug, PartialEq, WorthRecord)]
#[worth(name = "depot.custody", key(code), access = "owned")]
pub struct Custody {
    pub code: BoundedString<8>,
    pub holder: u64,
}

#[derive(Debug, PartialEq, WorthRecord)]
#[worth(name = "depot.tariff", key(code), access = "branch_read")]
pub struct Tariff {
    pub code: BoundedString<8>,
    pub cents: u64,
}

#[derive(WorthAction)]
#[worth(name = "depot.hand_over", writes(Custody, Tariff))]
pub struct HandOver {}

/// Reads who holds a parcel and changes nothing of it.
#[derive(WorthAction)]
#[worth(name = "depot.price", reads(Custody), writes(Tariff))]
pub struct Price {}

worth_program! {
    pub struct Depot;
    name: "depot",
    version: 1,
    entities: [],
    records: [Custody, Tariff],
    actions: [HandOver, Price],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn depot() -> (Home<Depot>, Session<Depot>) {
    let (home, _) =
        worth_query_open::HomeBuilder::<Depot>::new(RamMedia::new(&RamDisk::new()), config())
            .open()
            .unwrap();
    let session = home.session(principal(&home, "editor", EDITOR)).unwrap();
    session
        .act(Run::fresh(session.principal(), HandOver {}), |d, _| {
            d.put_record(Custody {
                code: text("a"),
                holder: 7,
            })?;
            d.put_record(Tariff {
                code: text("a"),
                cents: 90,
            })
        })
        .and_then(Acted::executed)
        .unwrap();
    (home, session)
}

#[test]
fn a_session_reads_a_branch_read_record_and_never_an_owned_one() {
    let (_home, session) = depot();
    assert_eq!(Custody::RECORD.access(), RecordAccess::Owned);
    assert_eq!(Tariff::RECORD.access(), RecordAccess::BranchRead);
    let tariff = session.record::<Tariff>(&[Value::text("a")]).unwrap();
    assert_eq!(tariff.unwrap().decode().unwrap().cents, 90);
    for code in ["a", "none"] {
        let refused = session.record::<Custody>(&[Value::text(code)]).map(|_| ());
        assert!(
            matches!(
                refused,
                Err(ref __e) if __e.code() == "HOST_ACCESS_DENIED"),
            "{refused:?}"
        );
    }
}

#[test]
fn an_action_reads_an_owned_record_it_declares_to_read_or_to_write() {
    let (_home, session) = depot();
    let who = session.principal();
    let key = [Value::text("a")];
    let (held, _) = session
        .act(Run::fresh(who, Price {}), |d, _| {
            let held = d.record::<Custody>(&key)?;
            let cents = held.as_ref().map_or(0, |c| c.holder);
            d.put_record(Tariff {
                code: text("b"),
                cents,
            })?;
            Ok(held)
        })
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(held.map(|c| c.holder), Some(7));
    let (held, _) = session
        .act(Run::fresh(who, HandOver {}), |d, _| {
            d.record::<Custody>(&key)
        })
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(held.map(|c| c.holder), Some(7));
}
