//! Inv 17 through genuine Memory and Directory Home sessions.

mod lifecycle;
mod program;
mod read;
mod shared_reviews;

use super::with_bootstrap_advancement_from_request;
use std::{path::Path, sync::Arc, time::Duration};
use worth_query_host::facade::{
    admission::authenticated_principal::{WorthQueryCancellationSource, WorthQueryLocalProcessPrincipal, WorthQueryRequestScope},
    audit::BranchAuditOperation,
    branches::{
        BranchDenial, BranchName, BranchRequestKey, CherryPickOptions,
        CherryPickParent as PatchParent, MergeDenial, PreviewOutcome, RefSpec,
    },
    forks::{AuthContext, ForkSpec},
    primary_graph::{
        WorthQueryElevationClosureKind,
        WorthQueryOperationAuthorizationDenialKind as AuthorizationKind,
        WorthQueryOperationAuthorizationRefusalKind as AuthorizationRefusal,
    },
    application_entry::WorthQueryApplicationRequestQueryDenial,
    runtime::time::ControlledTime,
    WorthQueryHomeCloseOptions, WorthQueryHomeClosePolicyRefused, WorthQueryRefusalCategory, WorthQueryUserFacingRefusal,
};
use worth_query_execution::facade::{
    application_home_integration::WorthQueryRootFastForwardDenial as FastForwardDenial,
    product::WorthQueryExpectedProductBranchAdoptionDenial as AdoptionDenial,
};
use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture;

worth_query_decl::facade::worth_query_authentication_audience!(ElevationCourt);
worth_query_decl::facade::worth_query_authentication_method!(LocalOperator);

type Session<'a> = worth_query_host::Session<'a, program::ElevationProgram>;
const TRANSFER_REFUSAL: &str = "query.execution.branch_merge.emergency_elevation_cannot_persist";

#[test]
fn emergency_elevation_is_lease_scoped_audited_and_never_transfers_between_branches() {
    session_and_branch(None);
    let path = super::fixture::location();
    session_and_branch(Some(&path));
}

#[test]
fn revocation_ends_a_live_lease_and_a_reopened_home_requires_new_authority() {
    revoked_lease(None);
    let path = super::fixture::location();
    revoked_lease(Some(&path));
}

fn revoked_lease(path: Option<&Path>) {
    let clock = Arc::new(ControlledTime::at_unix_secs(100));
    let home = program::open(path, Arc::clone(&clock));
    let requester = session(&home, "alice");
    let reviewer = session(&home, "bob");
    let approved = lifecycle::approve(&home, &requester, &reviewer);
    assert!(read::query(&requester, &approved).is_ok());
    let review = lifecycle::revoke(&home, &reviewer, approved);
    assert_eq!(
        review.closure_kind(),
        WorthQueryElevationClosureKind::Revoked
    );
    assert!(matches!(
        read::query(&requester, review.approved()),
        Err(WorthQueryApplicationRequestQueryDenial::CapabilityAdmission(_))
    ));
    if let Some(path) = path {
        let closed_at = requester
            .branches()
            .observe(requester.branch())
            .unwrap()
            .revision();
        // Graceful retirement drains runtime-owned publication receipts.
        drop(review);
        drop(requester);
        drop(reviewer);
        close(home);
        let reopened = program::open(Some(path), clock);
        let requester = session(&reopened, "alice");
        let restored = requester.branches().observe(requester.branch()).unwrap();
        assert_eq!(restored.revision(), closed_at);
        requires_fresh_approval(&requester);
        drop(requester);
        close(reopened);
    }
}

fn session_and_branch(path: Option<&Path>) {
    let clock = Arc::new(ControlledTime::at_unix_secs(100));
    let home = program::open(path, Arc::clone(&clock));
    let owner = session(&home, "alice");
    let reviewer = session(&home, "bob");
    let branches = owner.branches();
    let main = owner.branch();
    let before = branches.observe(main).unwrap();
    let name = BranchName::new("break-glass").unwrap();
    let source = branches
        .create_branch(main, &name, before.revision())
        .unwrap()
        .branch();
    let source_ref = RefSpec::Branch(name.clone());
    let main_ref = RefSpec::Branch(BranchName::new(before.name()).unwrap());

    let without_elevation = reviewer
        .branches()
        .diff_within(&program::disclosure(), &main_ref, &source_ref)
        .unwrap();
    let requester = owner.clone().on_branch(source);
    let approved = lifecycle::approve(&home, &requester, &reviewer.clone().on_branch(source));
    let rows =
        read::query(&requester, &approved).expect("the valid lease opens the protected query");
    assert_eq!(rows[0].account(), "account-1");
    assert!(!rows[0].activities().is_empty());
    assert!(read::query(&reviewer.clone().on_branch(source), &approved).is_err());
    assert!(read::query(&owner, &approved).is_err());

    let scoped = reviewer
        .branches()
        .diff_within(&program::disclosure(), &main_ref, &source_ref)
        .unwrap();
    assert_eq!(scoped.changes(), without_elevation.changes());
    assert!(matches!(
        reviewer
            .branches()
            .preview_merge_within(&program::disclosure(), &main_ref, &source_ref),
        Ok(PreviewOutcome::AlreadyCurrent)
    ));
    refused(branches.preview_merge(main, source));
    refused(branches.propose_merge(main, before.revision(), source, key("review elevation")));

    let elevated = branches.observe(source).unwrap();
    fast_forward_refused(branches.fast_forward(source, elevated.revision()));
    let hop = branches
        .create_branch(
            source,
            &BranchName::new("elevation-hop").unwrap(),
            elevated.revision(),
        )
        .unwrap();
    fast_forward_refused(branches.fast_forward(hop.branch(), hop.revision()));

    refused(branches.cherry_pick(
        main,
        before.revision(),
        &source_ref,
        PatchParent::Single,
        CherryPickOptions::default(),
    ));
    refused(branches.revert_commit(main, before.revision(), &source_ref, PatchParent::Single));
    let fork = requester
        .branches()
        .fork_environment(ForkSpec::sandbox("emergency-drill"))
        .unwrap();
    let promote = branches
        .allocate_promotion_key(&fork, main, before.revision())
        .unwrap();
    refused(branches.promote_from_fork(&fork, main, before.revision(), promote));
    fork.discard(&AuthContext::new(owner.current_principal(), &scope(&home)))
        .map_err(|(_, denial)| denial)
        .unwrap();
    assert_eq!(
        branches.observe(main).unwrap().revision(),
        before.revision()
    );
    assert_audit(&owner);

    clock.set_wall_unix_nanos(105 * 1_000_000_000);
    let Err(WorthQueryApplicationRequestQueryDenial::CapabilityAdmission(expired)) =
        read::query(&requester, &approved)
    else {
        panic!("the trusted-time boundary must refuse elevated admission");
    };
    assert_eq!(
        expired.kind(),
        AuthorizationKind::Refused(AuthorizationRefusal::ElevationExpired),
    );
    if let Some(path) = path {
        drop(approved);
        drop(requester);
        drop(reviewer);
        drop(owner);
        close(home);
        let reopened = program::open(Some(path), clock);
        let owner = session(&reopened, "alice");
        assert_audit(&owner);
        let restored = owner.branches().branch(&name).unwrap().unwrap().branch();
        requires_fresh_approval(&owner.clone().on_branch(restored));
        assert_eq!(
            owner.branches().observe(owner.branch()).unwrap().revision(),
            before.revision()
        );
        drop(owner);
        close(reopened);
    }
}

fn requires_fresh_approval(session: &Session<'_>) {
    let Err(WorthQueryApplicationRequestQueryDenial::CapabilityAdmission(denial)) =
        read::query_without_approval(session)
    else {
        panic!("reopening must require fresh authority for the retained elevation");
    };
    assert_eq!(
        denial.kind(),
        AuthorizationKind::Refused(AuthorizationRefusal::ElevationTransitionRequired),
    );
}

fn refused<T>(result: Result<T, BranchDenial>) {
    let Err(denial @ BranchDenial::Merge(MergeDenial::EmergencyElevationCannotPersist)) = result
    else {
        panic!("emergency authority must stay on its original branch");
    };
    assert_transfer_summary(&denial);
}

fn fast_forward_refused<T>(result: Result<T, BranchDenial>) {
    let Err(
        denial @ BranchDenial::FastForward(FastForwardDenial::Adoption(AdoptionDenial::Merge(
            MergeDenial::EmergencyElevationCannotPersist,
        ))),
    ) = result
    else {
        panic!("serving-root advance must refuse emergency elevation");
    };
    assert_transfer_summary(&denial);
}

fn assert_transfer_summary(denial: &BranchDenial) {
    let summary = denial.user_summary();
    assert_eq!(
        summary.category(),
        WorthQueryRefusalCategory::PermissionDenied
    );
    assert_eq!(summary.code(), Some(TRANSFER_REFUSAL));
}

fn assert_audit(owner: &Session<'_>) {
    let entries = owner.branches().audit_log(None, 32).unwrap();
    assert!(entries.iter().any(|entry| entry.principal().1 == "alice"
        && entry.branch() == "break-glass"
        && entry.operation() == Some(BranchAuditOperation::UseEmergencyElevation)
        && entry.refusal_code().is_none()));
    for operation in [
        BranchAuditOperation::ProposeMerge,
        BranchAuditOperation::FastForward,
        BranchAuditOperation::CherryPick,
        BranchAuditOperation::RevertCommit,
        BranchAuditOperation::PromoteFromFork,
    ] {
        assert!(
            entries.iter().any(|entry| entry.principal().1 == "alice"
                && entry.operation() == Some(operation)
                && entry.refusal_code() == Some(TRANSFER_REFUSAL)),
            "missing the typed emergency refusal for {}",
            operation.code(),
        );
    }
}

fn key(value: &str) -> BranchRequestKey {
    BranchRequestKey::new(value).unwrap()
}

fn close(home: program::Home) {
    let policy = home
        .runtime()
        .runtime()
        .installed_execution_policy()
        .unwrap();
    let scope = scope(&home);
    home.close_with(WorthQueryHomeCloseOptions::in_scope(policy, &scope))
        .unwrap_or_else(|failure| match failure {
            WorthQueryHomeClosePolicyRefused::Close(cause) => {
                panic!(
                    "Home retirement failed: {:?}, {:?}",
                    cause.query_denial(),
                    cause.directory_denial()
                );
            }
            other => panic!("Home could not fund retirement: {other:?}"),
        })
        .reclaim();
}

fn scope(home: &program::Home) -> WorthQueryRequestScope {
    let clock = home.runtime().runtime().runtime_clock().admission_clock();
    WorthQueryRequestScope::new(
        Some(clock.now() + Duration::from_secs(60)),
        WorthQueryCancellationSource::new().token(),
        clock.clone(),
    )
}

fn session<'a>(home: &'a program::Home, who: &str) -> Session<'a> {
    let scope = scope(home);
    let principal = WorthQueryLocalProcessPrincipal::new(
        fixture::schema_types::external_identity(who),
        ElevationCourt,
        LocalOperator,
        Duration::from_secs(120),
    )
    .unwrap()
    .admit(
        home.runtime().runtime().installed_schema(),
        scope.clock().clone(),
    )
    .unwrap()
    .authenticate_local(&scope)
    .unwrap();
    home.session(principal)
}
