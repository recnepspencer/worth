//! A steward's governance change checks the steward's right in the same
//! transaction that makes it: a revocation landing before the commit
//! refuses the whole change, and two stewards each adding an approval
//! group both keep theirs. A steward's summary of the protected branches
//! lists every one, whatever the steward may enter.

use std::num::NonZeroU8;
use worth_query_ops::OpsGovernanceTxExt;
use worth_query_ops::OpsGovernanceWriteExt;

use worth_authz::Error as Refusal;
use worth_query_decl::{Ability, BranchProtection, EntityId, Rights};
use worth_query_host::{Error, Grant, GrantTarget, Home, MAIN};

use super::fixture::{grant, principal, ram_home, Cad, OWNER, VIEWER};

pub(super) const ONE: NonZeroU8 = NonZeroU8::MIN;

/// Registers `name`, a reader of `MAIN` that may protect it.
pub(super) fn steward(home: &Home<Cad>, name: &str) -> EntityId {
    let who = principal(home, name, VIEWER);
    let label = format!("{name} protects");
    grant(
        home,
        (&label, who),
        &[Ability::Protect],
        GrantTarget::Branch(MAIN),
    );
    who
}

fn protects_grant(name: &str) -> EntityId {
    worth_query_host::grant_named(format!("{name} protects").as_bytes())
}

pub(super) fn missing(result: Result<impl std::fmt::Debug, Error>) -> Refusal {
    match result.map_err(worth_query_runtime::error_into_inner) {
        Err(worth_query_runtime::ErrorInner::Authz(refused)) => *refused,
        other => panic!("not an authorization refusal: {other:?}"),
    }
}

pub(super) fn protect_refused(who: EntityId, branch: worth_query_host::BranchId) -> Refusal {
    Refusal::MissingRight {
        principal: who,
        ability: Ability::Protect,
        target: GrantTarget::Branch(branch),
    }
}

#[test]
fn two_stewards_adding_different_approval_groups_both_keep_theirs() {
    let home = ram_home();
    let (ann, bea) = (steward(&home, "ann"), steward(&home, "bea"));
    let quality = home
        .govern(|tx| tx.set_principal(b"quality", true))
        .unwrap()
        .0;
    let structural = home
        .govern(|tx| tx.set_principal(b"structural", true))
        .unwrap()
        .0;
    let mut attempts = 0;
    home.govern(|g| {
        attempts += 1;
        g.require_branch_right(ann, MAIN, Ability::Protect)?;
        let before = g.approval_groups(MAIN)?;
        if attempts == 1 {
            // Bea's change lands after Ann's attempt read the groups.
            home.govern(|g| {
                g.require_branch_right(bea, MAIN, Ability::Protect)?;
                g.set_approval_group(MAIN, structural, Some(ONE))
            })
            .map(|(answer, _)| answer)
            .unwrap();
        }
        g.set_approval_group(MAIN, quality, Some(ONE))?;
        Ok::<_, Error>(before)
    })
    .map(|(answer, _)| answer)
    .unwrap();
    assert_eq!(attempts, 2, "ann's attempt ran again on bea's groups");
    let mut both = vec![(quality, ONE), (structural, ONE)];
    both.sort();
    assert_eq!(
        home.govern_read(|tx| tx.approval_groups(MAIN)).unwrap(),
        both
    );

    let two = NonZeroU8::new(2).unwrap();
    home.govern(|tx| tx.set_approval_group(MAIN, quality, Some(two)))
        .unwrap();
    home.govern(|tx| tx.set_approval_group(MAIN, structural, None))
        .unwrap();
    let left = home.govern_read(|tx| tx.approval_groups(MAIN)).unwrap();
    assert_eq!(left, vec![(quality, two)], "one group changed, one dropped");
}

#[test]
fn a_steward_revoked_mid_attempt_is_refused_and_lands_nothing() {
    let home = ram_home();
    let ann = steward(&home, "ann");
    let quality = home
        .govern(|tx| tx.set_principal(b"quality", true))
        .unwrap()
        .0;
    let (old, new) = (
        home.govern(|tx| tx.set_principal(b"old", true)).unwrap().0,
        home.govern(|tx| tx.set_principal(b"new", true)).unwrap().0,
    );
    let mut attempts = 0;
    let refused = home.govern(|g| {
        attempts += 1;
        g.require_branch_right(ann, MAIN, Ability::Protect)?;
        if attempts == 1 {
            let revoked = protects_grant("ann");
            home.govern(|tx| tx.revoke(GrantTarget::Branch(MAIN), revoked))
                .unwrap();
        }
        g.set_approval_group(MAIN, quality, Some(ONE))?;
        g.link_principals(old, new)
    });
    assert_eq!(missing(refused), protect_refused(ann, MAIN));
    assert_eq!(attempts, 2, "the revocation ran the attempt again");
    home.govern_read(|tx| {
        assert!(tx.approval_groups(MAIN)?.is_empty());
        assert!(!tx.linked_principals(old)?.contains(&new));
        Ok::<_, Error>(())
    })
    .unwrap();
}

#[test]
fn a_steward_without_the_right_is_refused_on_the_branch_it_names() {
    let home = ram_home();
    let reader = principal(&home, "reader", OWNER);
    let quality = home
        .govern(|tx| tx.set_principal(b"quality", true))
        .unwrap()
        .0;
    let refused = home.govern(|g| {
        g.require_branch_right(reader, MAIN, Ability::Protect)?;
        g.set_approval_group(MAIN, quality, Some(ONE))
    });
    assert_eq!(missing(refused), protect_refused(reader, MAIN));
    assert!(home
        .govern_read(|tx| tx.approval_groups(MAIN))
        .unwrap()
        .is_empty());
    let unknown = worth_query_host::BranchId::new(9_999);
    let absent = home.govern(|g| g.require_branch_right(reader, unknown, Ability::Protect));
    assert!(absent.is_err(), "a branch that does not exist refuses");
}

#[test]
fn the_protected_branch_summary_lists_branches_the_steward_cannot_enter() {
    let home = ram_home();
    let ann = steward(&home, "ann");
    let owner = home.session(principal(&home, "owner", OWNER)).unwrap();
    let release = owner.branches().create("release/1.0").unwrap();
    let explore = owner.branches().create("explore").unwrap();
    let quality = home
        .govern(|tx| tx.set_principal(b"quality", true))
        .unwrap()
        .0;
    home.govern(|tx| tx.set_approval_group(release, quality, Some(ONE)))
        .unwrap();
    let keeps_out = worth_query_host::grant_named(b"ann kept out of release");
    let deny = Grant::deny(
        keeps_out,
        ann,
        Rights::of(&[Ability::Enter]),
        GrantTarget::Branch(release),
    );
    home.govern(|tx| tx.grant(&deny)).unwrap();

    let ann_sees = home.session(ann).unwrap().branches().list("").unwrap();
    assert!(!ann_sees.iter().any(|(_, branch)| *branch == release));
    let summary = home
        .govern(|g| g.protected_branches(ann))
        .map(|(answer, _)| answer)
        .unwrap();
    let listed = summary.iter().find(|held| held.branch == release);
    let listed = listed.expect("release is listed though ann cannot enter it");
    assert_eq!(listed.name.as_deref(), Some("release/1.0"));
    let declared = worth_query_ops::OpsHome::new(&home)
        .governance()
        .protection(release)
        .unwrap();
    assert_eq!(listed.protection, declared);
    assert_eq!(listed.approval_groups, vec![(quality, ONE)]);
    assert!(
        summary.iter().all(|held| held.branch != explore),
        "an open branch is no protected branch"
    );
    assert!(summary
        .iter()
        .all(|held| held.protection != BranchProtection::open()));

    let shared = BranchProtection::open().forbid_delete();
    worth_query_ops::OpsHome::new(&home)
        .governance()
        .protect(explore, shared)
        .unwrap();
    let summary = home
        .govern(|g| g.protected_branches(ann))
        .map(|(answer, _)| answer)
        .unwrap();
    let explore_listed = summary.iter().find(|held| held.branch == explore);
    assert_eq!(explore_listed.map(|held| held.protection), Some(shared));
}

#[test]
fn the_protected_branch_summary_refuses_a_caller_without_protect_on_main() {
    let home = ram_home();
    let owner = principal(&home, "owner", OWNER);
    let ann = steward(&home, "ann");
    let summary = home.govern(|g| g.protected_branches(owner));
    assert_eq!(missing(summary), protect_refused(owner, MAIN));
    let revoked = protects_grant("ann");
    home.govern(|tx| tx.revoke(GrantTarget::Branch(MAIN), revoked))
        .unwrap();
    let summary = home.govern(|g| g.protected_branches(ann));
    assert_eq!(missing(summary), protect_refused(ann, MAIN));
}
