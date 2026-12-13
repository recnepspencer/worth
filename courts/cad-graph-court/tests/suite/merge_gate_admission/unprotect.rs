//! Unprotecting a branch — sharing it as private again — leaves it exactly
//! as a branch that was never protected: the same protection and sharing,
//! the same merge outcomes for no actor, a stranger and a granted actor on
//! every path, forks that inherit nothing, and all of it unchanged after a
//! WAL replay or a checkpoint and reopen.

use worth_authz::BranchProtection;
use worth_home::{ForkNote, Home};
use worth_relational::{DurabilityPolicy, Error, Sharing, MAIN};
use worth_store::RamDisk;

use super::{gate_home, merge_along, open, MERGER, PATHS, STRANGER};

/// How `MAIN` came to be private.
#[derive(Clone, Copy, Debug)]
enum History {
    NeverProtected,
    /// Shared under this protection, then shared as private again.
    Unprotected(BranchProtection),
}

/// Every flag at once, and sharing with no flag set: a shared branch that
/// is open still governs merges, so its unprotect must undo that too.
fn protections() -> [BranchProtection; 2] {
    let open = BranchProtection::open();
    let every = open
        .forbid_direct_writes()
        .require_distinct_approver()
        .forbid_delete()
        .forbid_merge_as_source()
        .forbid_merge_into()
        .forbid_branch_from()
        .share_workspace();
    [every, open]
}

fn lived(history: History, disk: &RamDisk) -> Home {
    let home = gate_home(disk);
    if let History::Unprotected(protection) = history {
        home.set_sharing(MAIN, Sharing::Shared(protection), None)
            .unwrap();
        home.set_sharing(MAIN, Sharing::Private, None).unwrap();
    }
    home
}

/// Everything a caller can observe of `MAIN`'s governance.
#[derive(Debug, PartialEq)]
struct Governance {
    protection: BranchProtection,
    sharing: Sharing,
    /// No actor, the stranger, the merger: each along every path.
    merges: Vec<Result<(), Error>>,
    fork_protection: BranchProtection,
    fork_sharing: Sharing,
}

fn observe(home: &Home) -> Governance {
    let mut merges = Vec::new();
    for actor in [None, Some(STRANGER), Some(MERGER)] {
        for path in PATHS {
            merges.push(merge_along(home, path, actor));
        }
    }
    let fork = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    Governance {
        protection: home.protection(MAIN).unwrap(),
        sharing: home.branch(MAIN).unwrap().sharing(),
        merges,
        fork_protection: home.protection(fork).unwrap(),
        fork_sharing: home.branch(fork).unwrap().sharing(),
    }
}

/// `MAIN`'s governance live, then after a reopen of the same disk
/// (checkpointed first when `checkpointed`).
fn observed(history: History, checkpointed: bool) -> (Governance, Governance) {
    let disk = RamDisk::new();
    let home = lived(history, &disk);
    let live = observe(&home);
    if checkpointed {
        home.checkpoint().unwrap();
    }
    drop(home);
    (live, observe(&open(&disk)))
}

#[test]
fn an_unprotected_main_governs_merges_and_forks_as_a_never_protected_one() {
    let never = observe(&lived(History::NeverProtected, &RamDisk::new()));
    assert_eq!(never.protection, BranchProtection::open());
    assert_eq!(never.sharing, Sharing::Private);
    for protection in protections() {
        let unprotected = observe(&lived(History::Unprotected(protection), &RamDisk::new()));
        assert_eq!(
            unprotected, never,
            "unprotecting {protection:?} left a trace"
        );
    }
}

#[test]
fn an_unprotected_main_stays_never_protected_through_wal_replay_and_a_checkpoint() {
    for checkpointed in [false, true] {
        let never = observed(History::NeverProtected, checkpointed);
        for protection in protections() {
            let unprotected = observed(History::Unprotected(protection), checkpointed);
            assert_eq!(
                unprotected, never,
                "unprotecting {protection:?} left a trace (checkpointed: {checkpointed})"
            );
        }
    }
}
