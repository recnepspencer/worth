//! A registry onboards a brand-new user on an open Home: authority is granted
//! through ordinary relationships, eligibility and execution follow, a
//! duplicate identity can never map twice, and all of it survives reopen.
use std::num::NonZeroUsize;
use worth_query_decl::facade::application_schema::fragment::RecordSelection as _;
use worth_query_decl::facade::application_schema::{ApplicationSchema, ApplicationSchemaMember};
use worth_query_host::facade::branches::RefSpec;
use worth_query_host::facade::eligibility::WorthQueryAbilityEligibility as Verdict;
use worth_query_host::facade::principal_registry::WorthQueryPrincipalRegistryRefusal as Refusal;
use worth_query_host::facade::WorthQueryHomeCloseOptions;
use worth_query_host::{GlobalQueryDenial, SessionGlobalDenial};

use super::branch_catalog_court::{cut, named};
use super::forked_home::on_each_medium;
use super::program::{identity, open, OTHER_SITE};
use super::registry_trace::RegistryTrace;
use super::*;

type RunDenial = SessionGlobalDenial;

/// Frank is no seeded operator; he joins at runtime as operator 10.
const FRANK: (&str, u64) = ("frank", 10);

pub(super) fn onboard(admin: &Session<'_>, subject: &str, operator: u64) -> Result<(), RunDenial> {
    onboard_into(admin, SITE, subject, operator)
}

fn onboard_into(
    admin: &Session<'_>,
    site: &str,
    subject: &str,
    operator: u64,
) -> Result<(), RunDenial> {
    let global = admin.global();
    let action = accounts::OnboardPrincipal {
        directory: site.to_owned(),
        identity: identity(subject),
        principal: operator,
    }
    .action(&global)?;
    global.run(action).map(drop)
}

pub(super) fn set_status(
    actor: &Session<'_>,
    site: &str,
    subject: &str,
    enabled: bool,
) -> Result<(), RunDenial> {
    let global = actor.global();
    let action = accounts::SetPrincipalStatus {
        directory: site.to_owned(),
        identity: identity(subject),
        enabled,
    }
    .action(&global)?;
    global.run(action).map(drop)
}

fn registry_refusal(denial: RunDenial) -> Option<Refusal> {
    match denial {
        RunDenial::Operation(GlobalQueryDenial::Registry(cause)) => Some(cause),
        _ => None,
    }
}

#[test]
fn post_fork_onboarding_and_revocation_follow_current_global_identity() {
    on_each_medium("global-registry", |world| {
        let mut trace = RegistryTrace::new("principal-visibility");
        let existing = cut(&world, "work/1");
        let main = world.session("admin");
        let branch_admin = main.clone().on_branch(existing.branch());
        assign(
            &branch_admin,
            "frank-approves-d3",
            FRANK.1,
            "approver",
            "D3",
        );
        let frank = world.session(FRANK.0).on_branch(existing.branch());
        assert_eq!(verdict(&frank, "D3"), Verdict::Unmapped);
        let initial = main
            .global()
            .snapshot()
            .unwrap()
            .rev()
            .sequence()
            .position();
        onboard(&main, FRANK.0, FRANK.1).expect("one global onboarding");
        let after_onboarding = main
            .global()
            .snapshot()
            .unwrap()
            .rev()
            .sequence()
            .position();
        trace.record("onboard", after_onboarding - initial, true);
        assert_eq!(verdict(&frank, "D3"), Verdict::Eligible);
        assert_eq!(verdict(&world.session(FRANK.0), "D3"), Verdict::Denied);
        let expected = main.global().snapshot().unwrap().rev().sequence();
        let read = || SiteDocuments {
            site: SITE.to_owned(),
        };
        let page = || NonZeroUsize::new(2).unwrap();
        let observe = |frank: &Session<'_>| {
            let result = frank.query_page(read(), page(), None).unwrap();
            assert_eq!(result.principal_sequence(), Some(expected));
            let committed = frank
                .run(ApproveDocument {
                    document: "D3".to_owned(),
                    approved: true,
                })
                .unwrap();
            assert_eq!(committed.receipt().principal_sequence(), Some(expected));
            result.principal_sequence().unwrap()
        };
        trace.record("forkRead", observe(&frank).position() - initial, true);
        drop((frank, branch_admin, main));
        let world = world.reopened();
        let main = world.session("admin");
        let branch = main
            .branches()
            .resolve_ref(&RefSpec::Branch(named("work/1")))
            .unwrap()
            .branch();
        let frank = world.session(FRANK.0).on_branch(branch);
        observe(&frank);
        let pinned = frank.pin_snapshot().unwrap();
        trace.record("pin", after_onboarding - initial, true);
        let pinned_before = pinned.query_page(read(), page(), None).unwrap();
        trace.record(
            "pinnedRead",
            pinned_before.principal_sequence().unwrap().position() - initial,
            true,
        );

        set_status(&main, SITE, FRANK.0, false).expect("one global revocation");
        let refused = frank
            .run(ApproveDocument {
                document: "D3".to_owned(),
                approved: false,
            })
            .expect_err("the next write by the already warm session refuses");
        use worth_query_host::facade::WorthQueryUserFacingRefusal as _;
        assert_eq!(
            refused.refusal_category(),
            worth_query_host::facade::WorthQueryRefusalCategory::PermissionDenied,
        );
        assert_eq!(verdict(&world.session(FRANK.0), "D3"), Verdict::Disabled);
        assert_eq!(verdict(&frank, "D3"), Verdict::Disabled);
        let pinned_refused = pinned.query_page(read(), page(), None).is_err();
        assert!(pinned_refused);
        let revoked = main
            .global()
            .snapshot()
            .unwrap()
            .rev()
            .sequence()
            .position()
            - initial;
        trace.record("revoke", revoked, true);
        trace.record("pinnedRead", revoked, !pinned_refused);
        trace.emit();
    });
}

#[test]
fn branch_administration_cannot_grant_global_onboarding() {
    on_each_medium("branch-registry-authority", |world| {
        let mut trace = RegistryTrace::new("branch-grants");
        let branch = cut(&world, "features/review").branch();
        let owner = world.session("admin");
        let manager = world.session("branch-manager").on_branch(branch);
        let before = owner.global().snapshot().unwrap().rev();
        assign(&manager, "manage-local-review", 84, "approver", "D3");
        assert_eq!(verdict(&manager, "D3"), Verdict::Eligible);
        assert_eq!(
            verdict(&world.session("branch-manager"), "D3"),
            Verdict::Denied
        );
        let result = onboard(&manager, "new-reviewer", 85);
        assert!(matches!(
            result,
            Err(SessionGlobalDenial::AuthorizationDenied)
        ));
        let after = owner.global().snapshot().unwrap().rev();
        assert_eq!(after, before);
        trace.record("grant", 0, true);
        trace.record(
            "branchOnboard",
            after.sequence().position() - before.sequence().position(),
            result.is_ok(),
        );
        trace.emit();
    });
}

#[test]
fn a_user_onboarded_at_runtime_is_granted_eligible_acts_and_survives_reopen() {
    let path = temp_home_path("onboarding");
    let clock = WorthQueryAdmissionClock::system();
    {
        let home = open(&path, &clock);
        let admin = session(&home, &clock, "admin");
        let frank = session(&home, &clock, FRANK.0);
        assert_eq!(
            verdict(&frank, "D3"),
            Verdict::Unmapped,
            "not yet onboarded"
        );
        onboard(&admin, FRANK.0, FRANK.1).expect("the admin onboards frank");
        assert_eq!(
            verdict(&frank, "D3"),
            Verdict::Denied,
            "mapped, no authority yet"
        );
        assign(&admin, "frank-approves-d3", FRANK.1, "approver", "D3");
        assert_eq!(verdict(&frank, "D3"), Verdict::Eligible);
        let roster = session(&home, &clock, "alice")
            .authority()
            .eligible_among(
                &approve("D1"),
                ViewApprovers::reference(),
                &[identity(FRANK.0)],
            )
            .expect("alice sees D1's approvers");
        assert_eq!(roster.verdict(&identity(FRANK.0)), Some(Verdict::Denied));
        assert!(approves(&frank, "D3"), "frank's own session acts");
        home.close_with(WorthQueryHomeCloseOptions::DEFAULT)
            .expect("the Home closes cleanly")
            .reclaim();
    }
    let home = open(&path, &clock);
    let frank = session(&home, &clock, FRANK.0);
    assert_eq!(
        verdict(&frank, "D3"),
        Verdict::Eligible,
        "authority survives reopen"
    );
    assert!(approves(&frank, "D3"));
}

#[test]
fn a_duplicate_identity_or_principal_is_refused_before_any_effect() {
    let path = temp_home_path("duplicate");
    let clock = WorthQueryAdmissionClock::system();
    let home = open(&path, &clock);
    let admin = session(&home, &clock, "admin");
    onboard(&admin, FRANK.0, FRANK.1).expect("first onboarding commits");
    let before = admin.global().snapshot().unwrap().rev();
    let again = onboard(&admin, FRANK.0, 11).expect_err("one identity maps once");
    assert_eq!(
        registry_refusal(again),
        Some(Refusal::IdentityAlreadyOnboarded)
    );
    // A seeded identity counts too: alice already maps.
    let seeded = onboard(&admin, "alice", 12).expect_err("alice is already mapped");
    assert_eq!(
        registry_refusal(seeded),
        Some(Refusal::IdentityAlreadyOnboarded)
    );
    let taken = onboard(&admin, "grace", FRANK.1).expect_err("operator 10 is frank");
    assert_eq!(
        registry_refusal(taken),
        Some(Refusal::PrincipalIdentityTaken)
    );
    assert_eq!(admin.global().snapshot().unwrap().rev(), before);
    // The registry declares the mapping identity unique: a duplicate cannot
    // be written by any path, not only refused by this handler.
    let declaration = <QmsSchema as ApplicationSchema>::global_declaration()
        .unwrap()
        .unwrap();
    let identity = accounts::PrincipalAccountRow::COL.external_identity;
    assert!(declaration.erased().members().iter().any(|member| matches!(
        member,
        ApplicationSchemaMember::Field { entity, field, unique: true, .. }
            if entity == identity.entity() && field == identity.field()
    )));
}

#[test]
fn only_the_onboarding_ability_onboards_and_disabling_stops_acting() {
    let path = temp_home_path("onboarding-authority");
    let clock = WorthQueryAdmissionClock::system();
    let home = open(&path, &clock);
    let alice = session(&home, &clock, "alice");
    let refused = onboard(&alice, FRANK.0, FRANK.1).expect_err("alice may not onboard");
    assert!(matches!(refused, RunDenial::AuthorizationDenied));
    assert_eq!(
        verdict(&session(&home, &clock, FRANK.0), "D1"),
        Verdict::Unmapped
    );
    let refused = set_status(&alice, SITE, "alice", false).expect_err("alice may not");
    assert!(matches!(refused, RunDenial::AuthorizationDenied));
    assert_eq!(verdict(&alice, "D1"), Verdict::Eligible);
    let admin = session(&home, &clock, "admin");
    let status = |enabled: bool| {
        set_status(&admin, SITE, "alice", enabled).expect("the admin sets alice's status")
    };
    status(false);
    assert_eq!(verdict(&alice, "D1"), Verdict::Disabled);
    assert!(!approves(&alice, "D1"), "a disabled account no longer acts");
    status(true);
    assert_eq!(verdict(&alice, "D1"), Verdict::Eligible);
    assert!(approves(&alice, "D1"));
}

#[test]
fn account_status_is_confined_to_the_accounts_own_directory() {
    let path = temp_home_path("two-sites");
    let clock = WorthQueryAdmissionClock::system();
    let home = open(&path, &clock);
    let admin = session(&home, &clock, "admin");
    let admin2 = session(&home, &clock, "admin2");
    onboard(&admin, FRANK.0, FRANK.1).expect("frank joins S1");
    onboard_into(&admin2, OTHER_SITE, "grace", 20).expect("grace joins S2");
    let before = admin.global().snapshot().unwrap().rev();
    // S2's operator cannot reach S1's accounts, onboarded or seeded, and an
    // S1 account answers exactly like an identity that exists nowhere.
    for subject in [FRANK.0, "alice", "admin", "ghost"] {
        for enabled in [false, true] {
            let refused =
                set_status(&admin2, OTHER_SITE, subject, enabled).expect_err("not an S2 account");
            assert_eq!(
                registry_refusal(refused),
                Some(Refusal::IdentityNotOnboarded)
            );
        }
    }
    // Naming S1 itself needs S1's onboarding ability.
    let refused = set_status(&admin2, SITE, "admin", false).expect_err("admin2 lacks S1");
    assert!(matches!(refused, RunDenial::AuthorizationDenied));
    // Symmetrically, S1's operator cannot reach grace.
    let refused = set_status(&admin, SITE, "grace", false).expect_err("not an S1 account");
    assert_eq!(
        registry_refusal(refused),
        Some(Refusal::IdentityNotOnboarded)
    );
    assert_eq!(admin.global().snapshot().unwrap().rev(), before);
    assert_eq!(
        verdict(&session(&home, &clock, "alice"), "D1"),
        Verdict::Eligible
    );
    // Each site's own operator manages its own accounts.
    set_status(&admin, SITE, FRANK.0, false).expect("S1 disables frank");
    assert_eq!(
        verdict(&session(&home, &clock, FRANK.0), "D1"),
        Verdict::Disabled
    );
    let refused = set_status(&admin2, OTHER_SITE, FRANK.0, true).expect_err("S2 cannot re-enable");
    assert_eq!(
        registry_refusal(refused),
        Some(Refusal::IdentityNotOnboarded)
    );
    assert_eq!(
        verdict(&session(&home, &clock, FRANK.0), "D1"),
        Verdict::Disabled
    );
    set_status(&admin, SITE, FRANK.0, true).expect("S1 re-enables frank");
    assert_eq!(
        verdict(&session(&home, &clock, FRANK.0), "D1"),
        Verdict::Denied
    );
    set_status(&admin2, OTHER_SITE, "grace", false).expect("S2 disables grace");
}
