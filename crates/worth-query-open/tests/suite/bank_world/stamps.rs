//! A row's stamp moves only with what its reader observes (S8): a teller's
//! edit of the sensitive tax id leaves a clerk's stamp byte-identical to
//! a twin world where no edit happened, while the teller's own stamp, and
//! the clerk's after an edit the clerk observes, both move.

use worth_query_decl::EntityRef;
use worth_query_host::{Home, SnapshotRead, Stamp};

use super::super::fixture::text;
use super::program::{
    act_teller, home, member, open_account, open_hub, Account, Bank, BankOp, CLERK, NORTH, TELLER,
};

/// The clerk's and the teller's stamps of the north account after
/// `edit` runs (or nothing does) on a freshly opened world.
fn stamps(edit: Option<fn(EntityRef<Account>) -> BankOp>) -> (Stamp, Stamp) {
    let home: Home<Bank> = home();
    let teller = member(&home, "teller", TELLER);
    let clerk = member(&home, "clerk", CLERK);
    let north = open_account(&teller, NORTH, open_hub(&teller), "north").account;
    if let Some(edit) = edit {
        act_teller(&teller, [edit(north)]).unwrap();
    }
    let stamp = |session: &worth_query_host::Session<Bank>| {
        session.pin().unwrap().stamp(north).unwrap().unwrap()
    };
    (stamp(&clerk), stamp(&teller))
}

#[test]
fn a_sensitive_edit_leaves_a_clerks_stamp_as_its_twin_without_one() {
    let untouched = stamps(None);
    let sensitive = stamps(Some(|north| BankOp::SetAccountTaxId {
        account: north,
        tax_id: text("TX-2"),
    }));
    assert_eq!(sensitive.0, untouched.0);
    assert_ne!(sensitive.1, untouched.1);
    let observed = stamps(Some(|north| BankOp::SetAccountLabel {
        account: north,
        label: text("renamed"),
    }));
    assert_ne!(observed.0, untouched.0);
}
