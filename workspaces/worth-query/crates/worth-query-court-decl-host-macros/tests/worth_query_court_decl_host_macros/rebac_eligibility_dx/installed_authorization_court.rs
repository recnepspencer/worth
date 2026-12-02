//! A Home's configuration governs its branches in place of its program: a
//! program installed for one site binds its branch abilities to that site.
use worth_query_host::facade::branches::{BranchAbility, BranchDenial};

use super::branch_catalog_court::named;
use super::program::{open_for_site, OTHER_SITE};
use super::*;

/// Who may read branches and cut one, in a Home installed for `site`.
fn may_cut(home: &QmsHome, clock: &WorthQueryAdmissionClock, subject: &str) -> bool {
    let session = session(home, clock, subject);
    let branches = session.branches();
    let head = match branches.observe(session.branch()) {
        Ok(head) => head,
        Err(BranchDenial::AbilityDenied(BranchAbility::ReadBranches)) => return false,
        Err(other) => panic!("{subject}: {other:?}"),
    };
    let name = named(&format!("cut-by-{subject}"));
    branches
        .create_branch(session.branch(), &name, head.revision())
        .is_ok()
}

#[test]
fn a_home_installed_for_another_site_is_governed_by_that_sites_roles() {
    for path in [None, Some(temp_home_path("installed-authorization"))] {
        let clock = WorthQueryAdmissionClock::system();
        let home = open_for_site(path.as_deref(), &clock, OTHER_SITE);
        assert!(
            !may_cut(&home, &clock, "admin"),
            "the program's site governs nothing"
        );
        assert!(
            may_cut(&home, &clock, "admin2"),
            "the installed site governs"
        );
        let Some(path) = path else { continue };
        home.close_with(worth_query_host::facade::WorthQueryHomeCloseOptions::DEFAULT)
            .unwrap();
        // The program's own site governs a Home opened without the configuration.
        let home = program::open(&path, &clock);
        assert!(may_cut(&home, &clock, "admin"));
        assert!(!may_cut(&home, &clock, "admin2"));
    }
}
