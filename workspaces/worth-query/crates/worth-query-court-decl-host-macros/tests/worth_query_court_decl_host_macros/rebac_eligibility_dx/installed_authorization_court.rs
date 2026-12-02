//! A Home's configuration governs its branches in place of its program: a
//! program installed for one site binds its branch abilities to that site, in
//! every session of the Home, however the Home was opened.
use worth_query_host::facade::admission::authenticated_principal::{
    WorthQueryCancellationSource, WorthQueryRequestScope,
};
use worth_query_host::facade::branches::{BranchAbility, BranchDenial};
use worth_query_host::facade::forks::{AuthContext, ForkDenial, ForkSpec};
use worth_query_host::facade::WorthQueryHomeCloseOptions;

use super::branch_catalog_court::named;
use super::program::{open_for_site, open_request_for_site, OTHER_SITE};
use super::*;

/// Who may read branches and cut one, in a Home installed for `site`.
fn may_cut(home: &QmsHome, clock: &WorthQueryAdmissionClock, subject: &str) -> bool {
    let session = session(home, clock, subject);
    if !reads(&session) {
        return false;
    }
    let branches = session.branches();
    let head = branches.observe(session.branch()).unwrap();
    let name = named(&format!("cut-by-{subject}"));
    branches
        .create_branch(session.branch(), &name, head.revision())
        .is_ok()
}

/// Whether `session` may read its Home's branches.
fn reads(session: &Session<'_>) -> bool {
    match session.branches().observe(session.branch()) {
        Ok(_) => true,
        Err(BranchDenial::AbilityDenied(BranchAbility::ReadBranches)) => false,
        Err(other) => panic!("{other:?}"),
    }
}

fn scope(clock: &WorthQueryAdmissionClock) -> WorthQueryRequestScope {
    WorthQueryRequestScope::new(
        None,
        WorthQueryCancellationSource::new().token(),
        clock.clone(),
    )
}

/// The installed site, and not the program's, governs a borrowed session, an
/// owned one, and a session in a fork of the Home.
fn governed_by_installed_site(home: &QmsHome, clock: &WorthQueryAdmissionClock) {
    assert!(
        !may_cut(home, clock, "admin"),
        "the program's site governs nothing"
    );
    assert!(may_cut(home, clock, "admin2"), "the installed site governs");
    for (subject, installed) in [("admin", false), ("admin2", true)] {
        let owned = session(home, clock, subject).into_owned();
        assert_eq!(
            owned.with_session(reads).unwrap(),
            installed,
            "owned {subject}"
        );
    }
    // Forking stays the program's own ability: its site's administrator forks.
    // What a fork reads of its branches, whether they still owe work, asks the
    // installed site too: the program's administrator, its creator, reads
    // nothing there, and nobody acts in a fork above its creator.
    let fork = session(home, clock, "admin")
        .branches()
        .fork_environment(ForkSpec::sandbox("staging/installed"))
        .expect("the program's site forks");
    for subject in ["admin", "admin2"] {
        let inside = fork
            .session(&principal(home, clock, subject), &scope(clock))
            .expect("a session in the fork");
        let owes = inside.has_open_obligations();
        assert!(
            matches!(
                owes,
                Err(ForkDenial::Origin(BranchDenial::AbilityDenied(
                    BranchAbility::ReadBranches
                )))
            ),
            "fork {subject}: {owes:?}"
        );
    }
    let auth = AuthContext::new(principal(home, clock, "admin"), &scope(clock));
    fork.discard(&auth).map_err(|(_, denial)| denial).unwrap();
}

#[test]
fn a_home_installed_for_another_site_is_governed_by_that_sites_roles() {
    for path in [None, Some(temp_home_path("installed-authorization"))] {
        let clock = WorthQueryAdmissionClock::system();
        let home = open_for_site(path.as_deref(), &clock, OTHER_SITE);
        governed_by_installed_site(&home, &clock);
        let Some(path) = path else { continue };
        home.close_with(WorthQueryHomeCloseOptions::DEFAULT)
            .unwrap();
        // The program's own site governs a Home opened without the configuration.
        let home = program::open(&path, &clock);
        assert!(may_cut(&home, &clock, "admin"));
        assert!(!may_cut(&home, &clock, "admin2"));
    }
}

/// An application that composes its own Host request installs the site's
/// abilities on it, and the opened Home, opened again from the same request,
/// keeps them.
#[test]
fn a_home_opened_from_its_request_keeps_the_installed_sites_roles() {
    for path in [
        None,
        Some(temp_home_path("installed-authorization-request")),
    ] {
        let clock = WorthQueryAdmissionClock::system();
        let home = open_request_for_site(path.as_deref(), &clock, OTHER_SITE);
        governed_by_installed_site(&home, &clock);
        let Some(path) = path else { continue };
        home.close_with(WorthQueryHomeCloseOptions::DEFAULT)
            .unwrap();
        let home = open_request_for_site(Some(&path), &clock, OTHER_SITE);
        assert!(!reads(&session(&home, &clock, "admin")));
        assert!(reads(&session(&home, &clock, "admin2")));
    }
}
