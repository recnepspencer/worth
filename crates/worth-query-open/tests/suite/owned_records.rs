//! An owned record opens only inside an action that declares it, by
//! `reads(..)` or by `writes(..)`: a session is refused it before anything
//! is read, whatever rights it holds. A record without `access` stays
//! readable by every session holding `Read`. That an action declaring
//! neither does not compile is the `undeclared_owned_record` fence.

use worth_query_decl::lowering::WorthRecord;
use worth_query_decl::{
    lowering::RecordAccess, worth_program, BoundedString, BranchAuthorization, RebacPolicy,
    WorthRecord,
};
use worth_query_host::{Acted, Draft, Error, Home, Run, Session};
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

#[worth_query_host::action(name = "depot.hand_over", writes(Custody, Tariff))]
pub fn hand_over(
    d: &mut Draft<'_, Depot, HandOver>,
    code: BoundedString<8>,
    holder: u64,
    cents: u64,
) -> Result<(), Error> {
    d.put_record(Custody {
        code: code.clone(),
        holder,
    })?;
    d.put_record(Tariff { code, cents })
}

#[worth_query_host::action(name = "depot.inspect_custody", writes(Custody, Tariff))]
pub fn inspect_custody(
    d: &mut Draft<'_, Depot, InspectCustody>,
    code: BoundedString<8>,
) -> Result<Option<Custody>, Error> {
    d.record::<Custody>(&code)
}

/// Reads who holds a parcel and changes nothing of it.
#[worth_query_host::action(name = "depot.price", reads(Custody), writes(Tariff))]
pub fn price(
    d: &mut Draft<'_, Depot, Price>,
    code: BoundedString<8>,
    tariff_code: BoundedString<8>,
) -> Result<Option<Custody>, Error> {
    let held = d.record::<Custody>(&code)?;
    let cents = held.as_ref().map_or(0, |c| c.holder);
    d.put_record(Tariff {
        code: tariff_code,
        cents,
    })?;
    Ok(held)
}

worth_program! {
    pub struct Depot;
    name: "depot",
    version: 1,



    declare: [HandOver, InspectCustody, Price, Custody, Tariff],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn depot() -> (Home<Depot>, Session<Depot>) {
    let (home, _) =
        worth_query_open::HomeBuilder::<Depot>::new(RamMedia::new(&RamDisk::new()), config())
            .open()
            .unwrap();
    let session = home.session(principal(&home, "editor", EDITOR)).unwrap();
    session
        .act(Run::fresh(HandOver {
            code: text("a"),
            holder: 7,
            cents: 90,
        }))
        .and_then(Acted::executed)
        .unwrap();
    (home, session)
}

#[test]
fn a_session_reads_a_branch_read_record_and_never_an_owned_one() {
    let (_home, session) = depot();
    assert_eq!(Custody::RECORD.access(), RecordAccess::Owned);
    assert_eq!(Tariff::RECORD.access(), RecordAccess::BranchRead);
    let tariff = session.record::<Tariff>(&text("a")).unwrap();
    assert_eq!(tariff.unwrap().decode().unwrap().cents, 90);
    for code in ["a", "none"] {
        let refused = session.record::<Custody>(&text(code)).map(|_| ());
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
    let key = text("a");
    let (held, _) = session
        .act(Run::fresh(Price {
            code: key.clone(),
            tariff_code: text("b"),
        }))
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(held.map(|c| c.holder), Some(7));
    let (held, _) = session
        .act(Run::fresh(InspectCustody { code: key }))
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(held.map(|c| c.holder), Some(7));
}
