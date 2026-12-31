//! A row's stamp moves only with what its reader observes (S8): a teller's
//! edit of the sensitive tax id leaves a clerk's stamp byte-identical to
//! a twin world where no edit happened, while the teller's own stamp, and
//! the clerk's after an edit the clerk observes, both move.

use worth_query_decl::EntityRef;
use worth_query_host::{Home, SnapshotRead, Stamp};

use super::super::fixture::text;
use super::program::{
    act, home, member, open_account, open_hub, Account, Bank, Teller, CLERK, NORTH, TELLER,
};

/// The clerk's and the teller's stamps of the north account after
/// `edit` runs (or nothing does) on a freshly opened world.
fn stamps(
    edit: Option<fn(&mut worth_query_host::Draft<'_, Bank, Teller>, EntityRef<Account>)>,
) -> (Stamp, Stamp) {
    let home: Home<Bank> = home();
    let teller = member(&home, "teller", TELLER);
    let clerk = member(&home, "clerk", CLERK);
    let north = open_account(&teller, NORTH, open_hub(&teller), "north").account;
    if let Some(edit) = edit {
        act::<Teller, _>(&teller, |w| {
            edit(w, north);
            Ok(())
        })
        .unwrap();
    }
    let stamp = |session: &worth_query_host::Session<Bank>| {
        session.pin().unwrap().stamp(north).unwrap().unwrap()
    };
    (stamp(&clerk), stamp(&teller))
}

#[test]
fn a_sensitive_edit_leaves_a_clerks_stamp_as_its_twin_without_one() {
    let untouched = stamps(None);
    let sensitive = stamps(Some(|w, north| {
        w.set(north, Account::TAX_ID, text("TX-2")).unwrap();
    }));
    assert_eq!(sensitive.0, untouched.0);
    assert_ne!(sensitive.1, untouched.1);
    let observed = stamps(Some(|w, north| {
        w.set(north, Account::LABEL, text("renamed")).unwrap();
    }));
    assert_ne!(observed.0, untouched.0);
}
