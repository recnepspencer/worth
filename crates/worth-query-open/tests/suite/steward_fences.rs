//! A steward's governance attempt is decided on the branch catalog and the
//! clock it publishes under, not only on the rows it read: a branch forked
//! and protected after a summary listed the branches runs the attempt
//! again, which lists it; a branch deleted after a group or grant was
//! added to it runs the attempt again, which refuses and leaves nothing
//! behind; and a right that expires before the commit runs the attempt
//! again, which refuses and lands nothing.

use std::time::Duration;
use worth_query_ops::OpsGovernanceTxExt;
use worth_query_ops::OpsGovernanceWriteExt;

use worth_query_decl::{Ability, BranchProtection, Rights, Timestamp};
use worth_query_host::{Error, Grant, GrantTarget, MAIN};
use worth_query_open::{RamDisk, RamMedia};
use worth_query_ops::TransactionFeed;

use super::fixture::{clock, config_at, open_on, principal, ram_home, OWNER, VIEWER};
use super::steward_governance::{missing, protect_refused, steward, ONE};

/// Asserts that nothing landed since `feed` subscribed.
fn nothing_landed(feed: Option<TransactionFeed>) {
    let feed = feed.expect("the interruption subscribed");
    assert_eq!(feed.poll().unwrap().unwrap(), Vec::new(), "nothing landed");
}

#[test]
fn a_branch_forked_and_protected_after_a_summary_reruns_it_which_lists_the_branch() {
    let home = ram_home();
    let ann = steward(&home, "ann");
    let owner = home.session(principal(&home, "owner", OWNER)).unwrap();
    let quality = home
        .govern(|tx| tx.set_principal(b"quality", true))
        .unwrap()
        .0;
    let shared = BranchProtection::open().forbid_delete();
    let mut attempts = 0;
    let summary = home
        .govern(|g| {
            attempts += 1;
            let summary = g.protected_branches(ann)?;
            if attempts == 1 {
                let release = owner.branches().create("release").unwrap();
                worth_query_ops::OpsHome::new(&home)
                    .governance()
                    .protect(release, shared)
                    .unwrap();
            }
            g.set_approval_group(MAIN, quality, Some(ONE))?;
            Ok::<_, Error>(summary)
        })
        .map(|(answer, _)| answer)
        .unwrap();
    assert_eq!(attempts, 2, "the fork ran the summary again");
    let release = owner.branches().lookup("release").unwrap();
    let listed = summary.iter().find(|held| held.branch == release);
    assert_eq!(listed.map(|held| held.protection), Some(shared));
}

#[test]
fn a_group_or_grant_added_to_a_branch_deleted_mid_attempt_is_refused_and_lands_nothing() {
    for granting in [false, true] {
        let home = ram_home();
        let ann = steward(&home, "ann");
        let owner = home.session(principal(&home, "owner", OWNER)).unwrap();
        let quality = home
            .govern(|tx| tx.set_principal(b"quality", true))
            .unwrap()
            .0;
        let release = owner.branches().create("release").unwrap();
        let entry = worth_query_host::grant_named(b"quality enters release");
        let enter = Rights::of(&[Ability::Enter]);
        let grant = Grant::allow(entry, quality, enter, GrantTarget::Branch(release));
        let (mut attempts, mut feed) = (0, None);
        let refused = home.govern(|g| {
            attempts += 1;
            g.require_branch_right(ann, MAIN, Ability::Protect)?;
            match granting {
                true => g.grant(&grant)?,
                false => g.set_approval_group(release, quality, Some(ONE))?,
            }
            if attempts == 1 {
                owner.branches().delete("release").unwrap();
                feed = Some(
                    worth_query_ops::OpsHome::new(&home)
                        .diagnostics()
                        .subscribe_transactions()
                        .unwrap(),
                );
            }
            Ok::<_, Error>(())
        });
        assert!(
            refused.is_err(),
            "the branch is gone (granting: {granting})"
        );
        assert_eq!(attempts, 2, "the deletion ran the attempt again");
        nothing_landed(feed);
    }
}

#[test]
fn a_right_expiring_mid_attempt_reruns_it_which_refuses_and_lands_nothing() {
    let clock = clock();
    let home = open_on(RamMedia::new(&RamDisk::new()), config_at(clock.clone()));
    let ann = principal(&home, "ann", VIEWER);
    let until = Timestamp::from_unix_micros(2_000_000);
    let id = worth_query_host::grant_named(b"ann protects for a second");
    let protect = Rights::of(&[Ability::Protect]);
    let brief = Grant::allow(id, ann, protect, GrantTarget::Branch(MAIN)).expiring_at(until);
    home.govern(|tx| tx.grant(&brief)).unwrap();
    let quality = home
        .govern(|tx| tx.set_principal(b"quality", true))
        .unwrap()
        .0;
    let (old, new) = (
        home.govern(|tx| tx.set_principal(b"old", true)).unwrap().0,
        home.govern(|tx| tx.set_principal(b"new", true)).unwrap().0,
    );
    let (mut attempts, mut feed) = (0, None);
    let refused = home.govern(|g| {
        attempts += 1;
        g.require_branch_right(ann, MAIN, Ability::Protect)?;
        if attempts == 1 {
            // To the grant's exclusive end: it no longer stands.
            clock.advance(Duration::from_secs(1)).unwrap();
            feed = Some(
                worth_query_ops::OpsHome::new(&home)
                    .diagnostics()
                    .subscribe_transactions()
                    .unwrap(),
            );
        }
        g.set_approval_group(MAIN, quality, Some(ONE))?;
        g.link_principals(old, new)
    });
    assert_eq!(missing(refused), protect_refused(ann, MAIN));
    assert_eq!(attempts, 2, "the expiry ran the attempt again");
    nothing_landed(feed);
    home.govern_read(|tx| {
        assert!(tx.approval_groups(MAIN)?.is_empty());
        assert!(!tx.linked_principals(old)?.contains(&new));
        Ok::<_, Error>(())
    })
    .unwrap();
}
