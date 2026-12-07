//! A pinned commit is read under current authority: an account onboarded and
//! granted after the commit reads it, while one revoked or never granted at
//! the head never does, on both media and across reopen.
use std::num::NonZeroUsize;

use worth_query_host::facade::audit::RecordedCommitIdentity;

use super::forked_home::{on_each_medium, ForkedHome};
use super::live_principal::WatchDocument;
use super::operator_registration::RegisterOperator;
use super::program::SITE;
use super::registry_court::{onboard, set_status};
use super::roles::PublishDocument;
use super::schema::ApproveDocument;
use super::{assign, revoke, Session};

/// No seeded operator record or account: grace joins after the pinned commit.
const GRACE: (&str, u64) = ("grace", 20);

const HISTORY: NonZeroUsize = NonZeroUsize::new(64).unwrap();

/// D1's approval as `reader` may read it at `commit`.
fn approval_at(reader: &Session<'_>, commit: RecordedCommitIdentity) -> Result<bool, String> {
    let snapshot = reader
        .snapshot_at_recorded_commit(commit, HISTORY)
        .map_err(|denial| format!("{denial:?}"))?;
    let rows = snapshot
        .query(WatchDocument {
            document: "D1".into(),
        })
        .map_err(|denial| format!("{denial:?}"))?;
    Ok(rows[0].approved)
}

/// Commit C0 with D1 unapproved, then approve D1 and admit grace afterwards:
/// a global account, a branch operator record and an approver grant on D1.
fn grant_grace_after_pinned_commit(world: &ForkedHome) -> RecordedCommitIdentity {
    let admin = world.session("admin");
    admin
        .run(PublishDocument {
            site: SITE.into(),
            document: "D6".into(),
        })
        .unwrap();
    let pinned = (*admin.pin_snapshot().unwrap().selected_commit()).into();
    world
        .session("alice")
        .run(ApproveDocument {
            document: "D1".into(),
            approved: true,
        })
        .unwrap();
    onboard(&admin, GRACE.0, GRACE.1).expect("grace joins the registry");
    admin
        .run(RegisterOperator {
            site: SITE.into(),
            subject: GRACE.0.into(),
            operator: GRACE.1,
        })
        .unwrap();
    assign(&admin, "grace-approves-d1", GRACE.1, "approver", "D1");
    pinned
}

/// A refusal by the head's grants, not by history or identity.
fn refused_by_grants(read: Result<bool, String>) -> bool {
    read.is_err_and(|denial| {
        denial.starts_with("Admission(") && denial.contains("PermissionDenied")
    })
}

/// A refusal of the account itself by the global registry.
fn refused_account(read: Result<bool, String>, refusal: &str) -> bool {
    read.is_err_and(|denial| denial.starts_with("PrincipalResolution(") && denial.contains(refusal))
}

#[test]
fn an_account_granted_after_a_commit_reads_it_under_current_authority() {
    on_each_medium("pinned-late-principal", |world| {
        let pinned = grant_grace_after_pinned_commit(&world);
        let grace = world.session(GRACE.0);
        assert_eq!(approval_at(&grace, pinned), Ok(false), "historical rows");
        let head = grace.query(WatchDocument {
            document: "D1".into(),
        });
        assert!(head.unwrap()[0].approved, "current rows");
        drop(grace);

        let world = world.reopened();
        let grace = world.session(GRACE.0);
        assert_eq!(approval_at(&grace, pinned), Ok(false), "after reopen");
        let admin = world.session("admin");
        let alice = world.session("alice");
        assert_eq!(approval_at(&alice, pinned), Ok(false), "granted at both");
        revoke(&admin, "alice-approves-d1");
        assert!(
            refused_by_grants(approval_at(&alice, pinned)),
            "a grant held at the commit but revoked at the head refuses"
        );
        assert_eq!(approval_at(&grace, pinned), Ok(false));
        set_status(&admin, SITE, GRACE.0, false).unwrap();
        assert!(refused_account(
            approval_at(&grace, pinned),
            "DisabledPrincipal"
        ));
    });
}

#[test]
fn a_pinned_commit_refuses_accounts_without_a_grant_at_the_head() {
    on_each_medium("pinned-ungranted-principal", |world| {
        let pinned = grant_grace_after_pinned_commit(&world);
        let grace = world.session(GRACE.0);
        assert_eq!(approval_at(&grace, pinned), Ok(false));
        revoke(&world.session("admin"), "grace-approves-d1");
        assert!(
            refused_by_grants(approval_at(&grace, pinned)),
            "revoked at the head"
        );
        assert!(
            refused_by_grants(approval_at(&world.session("erin"), pinned)),
            "never granted"
        );
        let frank = approval_at(&world.session("frank"), pinned);
        assert!(refused_account(frank, "UnknownPrincipal"), "no account");
        assert_eq!(approval_at(&world.session("alice"), pinned), Ok(false));
    });
}
