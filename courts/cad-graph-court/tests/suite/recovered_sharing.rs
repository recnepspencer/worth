//! A shared branch's protection comes back whole from a reopen — every
//! flag of it, replayed from the WAL or read from a checkpoint — so a
//! reopened home never lets through what the acknowledged protection
//! forbade.

use worth_authz::BranchProtection;
use worth_home::{ForkNote, Home};
use worth_relational::{DurabilityPolicy, Sharing, MAIN};
use worth_store::RamDisk;

use super::excel_derived::{chase, home, sheet, Calls};

/// Each flag alone, so a reopen that swaps two flags' places shows.
fn each_flag() -> [BranchProtection; 7] {
    let open = BranchProtection::open();
    [
        open.forbid_direct_writes(),
        open.require_distinct_approver(),
        open.forbid_delete(),
        open.forbid_merge_as_source(),
        open.forbid_merge_into(),
        open.forbid_branch_from(),
        open.share_workspace(),
    ]
}

fn open(disk: &RamDisk) -> Home {
    home(sheet((&Calls::default(), chase), None), disk)
}

/// Shares one fork of `MAIN` under each single flag, checkpointing first
/// when `checkpointed`, then reopens the home as a crash would leave it
/// and answers each fork's sharing, as shared and as reopened.
fn reopened_sharing(checkpointed: bool) -> Vec<(Sharing, Sharing)> {
    let disk = RamDisk::new();
    let first = open(&disk);
    let mut forks = Vec::new();
    for protection in each_flag() {
        let fork = first
            .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
            .unwrap();
        first
            .set_sharing(fork, Sharing::Shared(protection), None)
            .unwrap();
        forks.push((fork, first.branch(fork).unwrap().sharing()));
    }
    if checkpointed {
        first.checkpoint().unwrap();
    }
    drop(first);
    let reopened = open(&disk);
    forks
        .into_iter()
        .map(|(fork, shared)| (shared, reopened.branch(fork).unwrap().sharing()))
        .collect()
}

fn shared_whole(reopened: Vec<(Sharing, Sharing)>) {
    for ((shared, after), protection) in reopened.into_iter().zip(each_flag()) {
        assert_eq!(shared, Sharing::Shared(protection));
        assert_eq!(after, shared, "a reopen changed {protection:?}");
    }
}

#[test]
fn a_shared_protection_survives_wal_replay_whole() {
    shared_whole(reopened_sharing(false));
}

#[test]
fn a_shared_protection_survives_a_checkpoint_whole() {
    shared_whole(reopened_sharing(true));
}
