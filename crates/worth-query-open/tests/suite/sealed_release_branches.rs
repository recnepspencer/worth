//! A steward creating a protected branch can withhold rights from every
//! grant the fork copies: withholding `Protect` and `Fork` seals a release
//! branch, so not even its creator can reopen it or branch from it, while
//! the rights it kept still work there.

use worth_query_decl::{Ability, BranchProtection, Rights};
use worth_query_host::{Error, GrantTarget, Home, RefusalKind, Session, MAIN};
use worth_query_ops::OpsSessionBranchesExt;

use super::branch_lifecycle_rights::insert;
use super::fixture::{grant, principal, ram_home, Cad, OWNER};

const SEALED: &[Ability] = &[Ability::Protect, Ability::Fork];

/// A steward of `MAIN`: an owner of its rows that may also protect it.
fn steward(home: &Home<Cad>) -> Session<Cad> {
    let who = principal(home, "steward", OWNER);
    let protects = ("steward protects", who);
    grant(
        home,
        protects,
        &[Ability::Protect],
        GrantTarget::Branch(MAIN),
    );
    home.session(who).unwrap()
}

fn refused_kind(result: Result<impl std::fmt::Debug, Error>) -> RefusalKind {
    result.unwrap_err().kind()
}

#[test]
fn withholding_protect_and_fork_seals_a_release_its_creator_cannot_reopen() {
    let home = ram_home();
    let steward = steward(&home);
    let branches = steward.branches();
    let release = (branches.create_withholding("release/1.0", Rights::of(SEALED))).unwrap();
    let declared = worth_query_ops::OpsHome::new(&home)
        .governance()
        .protection(release)
        .unwrap();
    assert_ne!(declared, BranchProtection::open(), "its rule protects it");
    assert_eq!(branches.protection(release).unwrap(), declared);

    let reopen = branches.protect(release, BranchProtection::open());
    assert_eq!(refused_kind(reopen), RefusalKind::Authz);
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .governance()
            .protection(release)
            .unwrap(),
        declared
    );
    branches.switch(release).unwrap();
    assert_eq!(
        refused_kind(branches.create("release/1.0-copy")),
        RefusalKind::Authz
    );

    // What the ceiling kept stands: it enters, reads and merges into it.
    assert!(steward.pin().is_ok());
    branches.switch(MAIN).unwrap();
    let fix = branches.create("fix").unwrap();
    branches.switch(fix).unwrap();
    insert(&steward, "patched").unwrap();
    branches.switch(release).unwrap();
    let digest = branches
        .review(worth_query_host::ReviewTarget::Merge(fix))
        .unwrap()
        .digest()
        .unwrap();
    branches.merge_branch(fix, Some(digest), None).unwrap();
}

#[test]
fn a_release_created_inheriting_every_grant_lets_its_creator_reopen_it() {
    let home = ram_home();
    let steward = steward(&home);
    let branches = steward.branches();
    let release = branches.create("release/1.0").unwrap();
    branches.switch(release).unwrap();
    branches.create("release/1.0-copy").unwrap();
    branches.protect(release, BranchProtection::open()).unwrap();
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .governance()
            .protection(release)
            .unwrap(),
        worth_query_ops::OpsHome::new(&home)
            .governance()
            .protection(branches.create_withholding("open", Rights::NONE).unwrap())
            .unwrap(),
        "an unsealed release reopens to an ordinary branch's protection"
    );
}

#[test]
fn withholding_nothing_inherits_every_grant_and_withholding_enter_keeps_it_out() {
    let home = ram_home();
    let steward = steward(&home);
    let branches = steward.branches();
    let kept = branches.create_withholding("kept", Rights::NONE).unwrap();
    branches.switch(kept).unwrap();
    branches.create("kept-copy").unwrap();
    branches.protect(kept, BranchProtection::open()).unwrap();

    branches.switch(MAIN).unwrap();
    let hidden = (branches.create_withholding("hidden", Rights::of(&[Ability::Enter]))).unwrap();
    assert_eq!(refused_kind(branches.switch(hidden)), RefusalKind::Authz);
}
