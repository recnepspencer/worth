//! What a principal may do in a fork is never more than its origin granted,
//! the live Home grants now, and the fork's creator may do.
use worth_query_host::facade::forks::{ForkAbility, ForkDenial, ForkPrincipalPolicy, ForkSpec};
use worth_query_host::facade::{
    HomeWorldAccessDenial, WorthQueryRefusalCategory, WorthQueryUserFacingRefusal,
};

use super::forked_home::{on_each_medium, ForkedHome, SandboxFork};
use super::program::{identity, Principal};
use super::*;

/// The admin, also an approver of `D1` and `D2`, forks with impersonation.
fn fork_with_impersonation(world: &ForkedHome) -> SandboxFork {
    let admin = world.session("admin");
    assign(&admin, "admin-approves-d1", 1, "approver", "D1");
    assign(&admin, "admin-approves-d2", 1, "approver", "D2");
    world
        .fork(
            "admin",
            ForkSpec::sandbox("drill").principals(ForkPrincipalPolicy::ImpersonateInSandbox),
        )
        .expect("an administrator forks the site")
}

fn impersonated(world: &ForkedHome, fork: &SandboxFork, subject: &str) -> Principal {
    fork.impersonate(&world.principal("admin"), identity(subject), &world.scope())
        .expect("the creator impersonates inside its own fork")
}

fn approves_in(
    world: &ForkedHome,
    fork: &SandboxFork,
    principal: &Principal,
    document: &str,
) -> bool {
    let session = fork
        .session(principal, &world.scope())
        .expect("an open fork admits a session");
    approves(&session, document)
}

fn approved_in_home(world: &ForkedHome, document: &str) -> bool {
    world
        .session("carol")
        .query_page(
            SiteDocuments {
                site: SITE.to_owned(),
            },
            std::num::NonZeroUsize::new(2).unwrap(),
            None,
        )
        .expect("a reader reads the site")
        .rows()
        .iter()
        .any(|row| row.id == document && row.approved)
}

#[test]
fn a_fork_acts_on_its_own_copy_of_the_home() {
    on_each_medium("fork-copy", |world| {
        let fork = fork_with_impersonation(&world);
        let alice = impersonated(&world, &fork, "alice");
        assert!(approves_in(&world, &fork, &alice, "D1"));
        assert!(!approved_in_home(&world, "D1"), "the Home is untouched");
    });
}

#[test]
fn a_grant_made_inside_a_fork_grants_nothing() {
    on_each_medium("fork-self-grant", |world| {
        let fork = fork_with_impersonation(&world);
        let admin = world.principal("admin");
        let in_fork = fork
            .session(&admin, &world.scope())
            .expect("the creator acts in its fork");
        assign(&in_fork, "alice-approves-d2", 2, "approver", "D2");
        let alice = impersonated(&world, &fork, "alice");
        assert!(!approves_in(&world, &fork, &alice, "D2"));
        assert!(
            approves_in(&world, &fork, &alice, "D1"),
            "what its origin granted"
        );
    });
}

#[test]
fn revoking_a_grant_in_the_live_home_revokes_it_in_the_fork() {
    on_each_medium("fork-live-revocation", |world| {
        let fork = fork_with_impersonation(&world);
        let alice = impersonated(&world, &fork, "alice");
        revoke(&world.session("admin"), "alice-approves-d1");
        assert!(!approves_in(&world, &fork, &alice, "D1"));
    });
}

#[test]
fn revoking_the_creators_grant_lowers_everyone_in_the_fork() {
    on_each_medium("fork-creator-revocation", |world| {
        let fork = fork_with_impersonation(&world);
        let alice = impersonated(&world, &fork, "alice");
        revoke(&world.session("admin"), "admin-approves-d1");
        assert!(!approves_in(&world, &fork, &alice, "D1"));
        assert!(
            approves(&world.session("alice"), "D1"),
            "the Home is not a fork"
        );
    });
}

#[test]
fn a_fork_cursor_loses_access_when_its_creator_loses_the_live_grant() {
    on_each_medium("fork-cursor-creator-revocation", |world| {
        let fork = world
            .fork("admin", ForkSpec::sandbox("reader"))
            .expect("the owner creates a sandbox");
        let carol = world.principal("carol");
        let session = fork.session(&carol, &world.scope()).unwrap();
        let documents = || SiteDocuments {
            site: SITE.to_owned(),
        };
        let limit = std::num::NonZeroUsize::new(2).unwrap();
        let first = session.query_page(documents(), limit, None).unwrap();
        let cursor = first.next_cursor().expect("more documents remain");
        let second = session
            .query_page(documents(), limit, Some(cursor))
            .unwrap();
        assert_eq!(second.rows()[0].id, program::DOCUMENTS[2]);

        revoke(&world.session("admin"), "admin-reads-site");

        let denied = session
            .query_page(documents(), limit, Some(cursor))
            .unwrap_err();
        assert_eq!(
            denied.refusal_category(),
            WorthQueryRefusalCategory::PermissionDenied
        );
        let live = world
            .session("carol")
            .query_page(documents(), limit, None)
            .unwrap();
        assert_eq!(live.rows()[0].id, program::DOCUMENTS[0]);
    });
}

#[test]
fn an_impersonated_principal_acts_only_in_the_fork_that_confined_it() {
    on_each_medium("fork-confinement", |world| {
        let fork = fork_with_impersonation(&world);
        let alice = impersonated(&world, &fork, "alice");
        assert!(
            !approves(&world.home.session(&alice), "D1"),
            "not in the Home"
        );
        let sibling = world
            .fork(
                "admin",
                ForkSpec::sandbox("sibling").principals(ForkPrincipalPolicy::ImpersonateInSandbox),
            )
            .expect("a second fork");
        assert_ne!(fork.incarnation_domain(), sibling.incarnation_domain());
        assert!(
            !approves_in(&world, &sibling, &alice, "D1"),
            "not in another environment of the same Home"
        );
    });
}

#[test]
fn only_the_creator_of_a_fork_that_allows_it_impersonates() {
    on_each_medium("fork-impersonation", |world| {
        let fork = fork_with_impersonation(&world);
        let refused = fork.impersonate(&world.principal("alice"), identity("bob"), &world.scope());
        assert!(matches!(refused, Err(ForkDenial::NotForker)));
        let inherits = world
            .fork("admin", ForkSpec::sandbox("inherits"))
            .expect("a fork that inherits principals");
        let refused =
            inherits.impersonate(&world.principal("admin"), identity("alice"), &world.scope());
        assert!(matches!(refused, Err(ForkDenial::ImpersonationNotAllowed)));
        revoke(&world.session("admin"), "admin-site");
        let refused =
            fork.impersonate(&world.principal("admin"), identity("alice"), &world.scope());
        assert!(matches!(
            refused,
            Err(ForkDenial::AbilityDenied(ForkAbility::ImpersonateInSandbox))
        ));
    });
}

#[test]
fn forking_needs_the_ability_the_program_names_for_it() {
    on_each_medium("fork-ability", |world| {
        let refused = world.fork("alice", ForkSpec::sandbox("drill")).err();
        assert!(matches!(
            refused,
            Some(ForkDenial::AbilityDenied(ForkAbility::ForkEnvironment))
        ));
        let sends = ForkSpec::sandbox("drill")
            .outbound(worth_query_host::facade::forks::OutboundPosture::LiveOutboundOverride);
        assert!(matches!(
            world.fork("admin", sends).err(),
            Some(ForkDenial::AbilityNotDeclared(
                ForkAbility::LiveOutboundOverride
            ))
        ));
    });
}

#[test]
fn a_nested_fork_cannot_widen_its_parents_origin_ceiling() {
    on_each_medium("fork-ancestor-ceiling", |world| {
        let parent = fork_with_impersonation(&world);
        let admin = world.principal("admin");
        let inside = parent.session(&admin, &world.scope()).unwrap();
        // D2 was absent for Alice when the parent forked. Both heads now
        // grant it, so the child's own origin and live Home would allow it.
        assign(&inside, "alice-approves-d2", 2, "approver", "D2");
        assign(
            &world.session("admin"),
            "alice-approves-d2",
            2,
            "approver",
            "D2",
        );
        assert!(approves(&world.session("alice"), "D2"));
        let child = inside
            .branches()
            .fork_environment(
                ForkSpec::sandbox("child").principals(ForkPrincipalPolicy::ImpersonateInSandbox),
            )
            .unwrap();
        drop(inside);
        drop((parent, child));
        let world = world.reopened();
        let child = world
            .session("admin")
            .branches()
            .open_fork("child")
            .unwrap();
        let alice = impersonated(&world, &child, "alice");
        assert!(
            approves_in(&world, &child, &alice, "D1"),
            "the rested ceiling admits an original grant"
        );
        assert!(
            !approves_in(&world, &child, &alice, "D2"),
            "the parent's origin forbids the later grant"
        );
    });
}

#[test]
fn a_confined_fork_creator_cannot_create_a_nested_fork() {
    on_each_medium("fork-confined-creator", |world| {
        let parent = fork_with_impersonation(&world);
        let confined_admin = impersonated(&world, &parent, "admin");
        let session = parent.session(&confined_admin, &world.scope()).unwrap();
        assert!(matches!(
            session
                .branches()
                .fork_environment(ForkSpec::sandbox("undiscardable")),
            Err(ForkDenial::NotForker),
        ));
    });
}

#[test]
fn a_fork_session_reaches_no_home_world_access() {
    on_each_medium("fork-world-access", |world| {
        let fork = world
            .fork("admin", ForkSpec::sandbox("inspect"))
            .expect("an administrator forks the site");
        let branches = world.home.branches();
        let live = world.session("admin");
        assert!(branches.installed_product_branches(&live).is_ok());
        let forked = fork
            .session(&world.principal("admin"), &world.scope())
            .expect("the fork is open");
        assert!(matches!(
            branches.installed_product_branches(&forked),
            Err(HomeWorldAccessDenial::ForeignSession)
        ));
    });
}
