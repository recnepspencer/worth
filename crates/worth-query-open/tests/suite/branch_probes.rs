//! A probe of a right on a branch answers what the branch door answers,
//! protection and preconditions included: committing to a branch closed
//! to direct writes, forking one closed to branching, merging into one
//! closed to merges, and deleting `MAIN`, a protected branch, a branch
//! under an open gesture or one the principal may not enter all probe
//! `false` exactly as the attempt refuses. A branch entered only for a
//! purpose is found to delete only by a session reading for it.

use worth_query_decl::{Ability, BranchProtection, PurposeId, Rights};
use worth_query_host::{
    Acted, BranchId, DurabilityPolicy, ForkGrantCeiling, Grant, GrantTarget, Home, Run, Session,
    MAIN,
};

use super::fixture::{entrant, principal, ram_home, Cad, OWNER};

/// A home and the session of a principal holding every data and
/// lifecycle right on `MAIN`, and so on every branch it forks.
fn owned() -> (Home<Cad>, Session<Cad>) {
    let home = ram_home();
    let owner = home.session(principal(&home, "owner", OWNER)).unwrap();
    (home, owner)
}

/// Whether `session` lands a commit on its branch, by trying.
fn commits(session: &Session<Cad>) -> bool {
    let inserted = session.act(Run::fresh(crate::suite::fixture::InsertPart {
        scope: None,
        name: crate::suite::fixture::text("probe"),
        x: 0,
        y: 0,
    }));
    inserted.and_then(Acted::executed).is_ok()
}

/// Whether `session` forks its branch as `name`, by trying.
fn forks(session: &Session<Cad>, name: &str) -> bool {
    let (durability, ceiling) = (
        DurabilityPolicy::PowerLossDurable,
        ForkGrantCeiling::inherit_all(),
    );
    session.branches().fork(name, durability, ceiling).is_ok()
}

/// A branch forked from `session`'s as `name` holding one commit of its
/// own, the session left where it stood.
fn feature(session: &Session<Cad>, name: &str) -> BranchId {
    let base = session.current_branch().unwrap();
    let branch = session.branches().create(name).unwrap();
    session.branches().switch(branch).unwrap();
    assert!(commits(session));
    session.branches().switch(base).unwrap();
    branch
}

/// Whether `session` merges `source` into its branch, by trying.
fn merges(session: &Session<Cad>, source: BranchId) -> bool {
    (session.branches())
        .merge_branch(source, None, None)
        .is_ok()
}

/// What `session` probes for `ability` on `branch`.
fn probe(session: &Session<Cad>, ability: Ability, branch: BranchId) -> bool {
    session.can(ability, GrantTarget::Branch(branch)).unwrap()
}

#[test]
fn committing_and_forking_probe_as_the_branch_protection_decides() {
    let (home, owner) = owned();
    assert_eq!(
        (probe(&owner, Ability::Commit, MAIN), commits(&owner)),
        (true, true)
    );
    assert_eq!(
        (probe(&owner, Ability::Fork, MAIN), forks(&owner, "a")),
        (true, true)
    );
    let governance = worth_query_ops::OpsHome::new(&home).governance();
    let closed = BranchProtection::open()
        .forbid_direct_writes()
        .forbid_branch_from();
    governance.protect(MAIN, closed).unwrap();
    assert_eq!(
        (probe(&owner, Ability::Commit, MAIN), commits(&owner)),
        (false, false)
    );
    assert_eq!(
        (probe(&owner, Ability::Write, MAIN), commits(&owner)),
        (false, false)
    );
    assert_eq!(
        (probe(&owner, Ability::Fork, MAIN), forks(&owner, "b")),
        (false, false)
    );
}

#[test]
fn merging_probes_as_the_target_protection_decides() {
    let (home, owner) = owned();
    let first = feature(&owner, "first");
    assert_eq!(
        (probe(&owner, Ability::Merge, MAIN), merges(&owner, first)),
        (true, true)
    );
    // Merging is decided by the merge right and the target's protection,
    // never by entering the target: the probe follows the door.
    let second = feature(&owner, "second");
    let governance = worth_query_ops::OpsHome::new(&home).governance();
    let id = worth_query_host::grant_named(b"owner-out-of-main");
    let enter = Rights::of(&[Ability::Enter]);
    let denial = Grant::deny(id, owner.principal(), enter, GrantTarget::Branch(MAIN));
    home.govern(|tx| tx.grant(&denial)).unwrap();
    assert_eq!(probe(&owner, Ability::Merge, MAIN), merges(&owner, second));
    home.govern(|tx| tx.revoke(GrantTarget::Branch(MAIN), id))
        .unwrap();
    let third = feature(&owner, "third");
    let closed = BranchProtection::open().forbid_merge_into();
    governance.protect(MAIN, closed).unwrap();
    assert_eq!(
        (probe(&owner, Ability::Merge, MAIN), merges(&owner, third)),
        (false, false)
    );
}

#[test]
fn deleting_probes_as_the_delete_door_decides() {
    let (home, owner) = owned();
    let deletes = |name: &str| owner.branches().delete(name).is_ok();
    // An open branch, before and after it goes.
    let scratch = owner.branches().create("scratch").unwrap();
    assert_eq!(
        (probe(&owner, Ability::Delete, scratch), deletes("scratch")),
        (true, true)
    );
    // `MAIN` is never deleted.
    assert!(!probe(&owner, Ability::Delete, MAIN));
    // A branch whose protection forbids deleting it.
    let release = owner.branches().create("release/1").unwrap();
    assert_eq!(
        (
            probe(&owner, Ability::Delete, release),
            deletes("release/1")
        ),
        (false, false)
    );
    // A branch a gesture is open over.
    let drafting = owner.branches().create("drafting").unwrap();
    owner.branches().switch(drafting).unwrap();
    let gesture = owner.begin_gesture().unwrap();
    assert_eq!(
        (
            probe(&owner, Ability::Delete, drafting),
            deletes("drafting")
        ),
        (false, false)
    );
    gesture.cancel().unwrap();
    owner.branches().switch(MAIN).unwrap();
    // A branch the principal holds delete on but may not enter.
    let kept = owner.branches().create("kept").unwrap();
    let id = worth_query_host::grant_named(b"owner-kept-out");
    let enter = Rights::of(&[Ability::Enter]);
    let denial = Grant::deny(id, owner.principal(), enter, GrantTarget::Branch(kept));
    home.govern(|tx| tx.grant(&denial)).unwrap();
    assert_eq!(
        (probe(&owner, Ability::Delete, kept), deletes("kept")),
        (false, false)
    );
}

#[test]
fn deleting_a_branch_entered_for_a_purpose_probes_as_the_session_reads() {
    let (home, owner) = owned();
    let audited = owner.branches().create("audited").unwrap();
    let audit = PurposeId::new(3);
    let auditor = entrant(&home, "auditor");
    let on_branch = GrantTarget::Branch(audited);
    let (delete, enter) = (
        worth_query_host::grant_named(b"auditor deletes"),
        worth_query_host::grant_named(b"auditor enters"),
    );
    let rights = |ability| Rights::of(&[ability]);
    home.govern(|tx| {
        tx.grant(&Grant::allow(
            delete,
            auditor,
            rights(Ability::Delete),
            on_branch,
        ))
    })
    .unwrap();
    let bound = Grant::allow(enter, auditor, rights(Ability::Enter), on_branch).for_purpose(audit);
    home.govern(|tx| tx.grant(&bound)).unwrap();
    let plain = home.session(auditor).unwrap();
    let auditing = home.session(auditor).unwrap().with_purpose(Some(audit));
    let deletes = |session: &Session<Cad>| session.branches().delete("audited").is_ok();
    assert_eq!(
        (probe(&plain, Ability::Delete, audited), deletes(&plain)),
        (false, false)
    );
    assert_eq!(
        (
            probe(&auditing, Ability::Delete, audited),
            deletes(&auditing)
        ),
        (true, true)
    );
}
