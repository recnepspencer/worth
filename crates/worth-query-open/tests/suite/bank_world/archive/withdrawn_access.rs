//! The clerk loses a regional grant after the archive's base. No restore of
//! the base gives it back unless the operator says so.

use std::path::PathBuf;

use worth_query_decl::{EntityId, EntityRef};
use worth_query_host::SnapshotRead;
use worth_query_open::{
    HomeBuilder, IsolatedHome, LaterAuthority, PrefixReport, RestoreReport, VerifiedPrefix,
};

use super::super::program::{Account, Bank};

/// Restores the base into the destinations `child` names, returning the one
/// whose operator acknowledged that the clerk reads `account` again.
pub(super) fn stays_withdrawn_unless_acknowledged<'a>(
    (base, report): (impl Fn() -> VerifiedPrefix<'a>, PrefixReport),
    child: impl Fn(&str) -> (HomeBuilder<Bank>, PathBuf),
    (clerk, account): (EntityId, EntityRef<Account>),
) -> (IsolatedHome<Bank>, RestoreReport) {
    let later = report.later_revocations;
    assert_eq!((later.grants, later.principals), (1, 0));
    assert_eq!((later.memberships, later.spent_nonces), (0, 0));

    let (undecided, path) = child("undecided");
    let Err(ref err) = undecided.restore_through(base()) else {
        panic!("the clerk's grant came back unasked");
    };
    let found = worth_query_open::OpenErrorExt::revoked_later(err).expect("revoked later");
    assert_eq!(*found, report);
    assert!(!path.exists());

    let (applied, _) = child("applied");
    let applied = applied.later_authority(LaterAuthority::Apply);
    let (applied, restored) = applied.restore_through(base()).unwrap();
    assert_eq!(restored.prefix, report);
    assert!(!applied.inspect(clerk).unwrap().exists(account).unwrap());
    applied.close().unwrap();

    let (acknowledged, _) = child("base");
    let read = LaterAuthority::Acknowledge(Box::new(*found));
    acknowledged
        .later_authority(read)
        .restore_through(base())
        .unwrap()
}
