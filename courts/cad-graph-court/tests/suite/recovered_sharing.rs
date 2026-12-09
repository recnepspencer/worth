//! A shared branch's protection comes back whole from a reopen — every
//! flag of it, replayed from the WAL or read from a checkpoint — so a
//! reopened home never lets through what the acknowledged protection
//! forbade.

use worth_authz::BranchProtection;
use worth_relational::{DurabilityPolicy, Home, Sharing, MAIN};
use worth_store::RamDisk;

use super::excel_derived::{chase, home, sheet, Calls};

fn protection() -> BranchProtection {
    BranchProtection::open()
        .forbid_delete()
        .forbid_merge_as_source()
        .forbid_branch_from()
        .share_workspace()
}

fn open(disk: &RamDisk) -> Home {
    home(sheet((&Calls::default(), chase), None), disk)
}

/// Shares a fork of `MAIN` under [`protection`], checkpointing first when
/// `checkpointed`, then reopens the home as a crash would leave it.
fn reopened_sharing(checkpointed: bool) -> Sharing {
    let disk = RamDisk::new();
    let first = open(&disk);
    let fork = first
        .fork(MAIN, DurabilityPolicy::PowerLossDurable)
        .unwrap();
    first
        .set_sharing(fork, Sharing::Shared(protection()))
        .unwrap();
    assert_eq!(
        first.branch(fork).unwrap().sharing(),
        Sharing::Shared(protection())
    );
    if checkpointed {
        first.checkpoint().unwrap();
    }
    drop(first);
    open(&disk).branch(fork).unwrap().sharing()
}

#[test]
fn a_shared_protection_survives_wal_replay_whole() {
    assert_eq!(reopened_sharing(false), Sharing::Shared(protection()));
}

#[test]
fn a_shared_protection_survives_a_checkpoint_whole() {
    assert_eq!(reopened_sharing(true), Sharing::Shared(protection()));
}
