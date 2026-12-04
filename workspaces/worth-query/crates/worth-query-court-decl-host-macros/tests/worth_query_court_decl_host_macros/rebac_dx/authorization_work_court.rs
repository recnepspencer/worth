//! A commit's authorization work, counted by its ledger, depends on the path
//! to the edited case, not on how many cases the actor can reach (#777).
use worth_query_host::facade::admission::authenticated_principal::WorthQueryAdmissionTimeController;
use worth_query_host::facade::WorthQueryHomeCloseOptions;

use super::program::{open_with_site_one_cases, principal};
use super::schema::AnnotateCase;
use super::temp_home_path;

/// `(paths evaluated, edges inspected)` for one annotation of case 10 by the
/// site-1 manager, in a board with `site_one_cases` more cases at site 1.
fn annotation_work(label: &str, site_one_cases: u64) -> (u64, u64) {
    let time = WorthQueryAdmissionTimeController::new().expect("controlled clock");
    let _held = time.hold();
    let clock = time.clock();
    let path = temp_home_path(label);
    let home = open_with_site_one_cases(&path, &clock, site_one_cases);
    let session = home.session(principal(&home, &clock, "manager"));
    let (_, ledger) = session
        .with_work_ledger()
        .run(AnnotateCase { case: 10, note: 7 })
        .expect("the manager annotates a site-1 case");
    let work = (
        ledger.authorization_paths_evaluated(),
        ledger.authorization_edges_inspected(),
    );
    drop(session);
    home.close_with(WorthQueryHomeCloseOptions::DEFAULT)
        .expect("Home closes")
        .reclaim();
    let _ = std::fs::remove_dir_all(path);
    work
}

#[test]
fn a_commit_authorizes_in_work_independent_of_the_actors_reach() {
    let narrow = annotation_work("authorization-work-narrow", 0);
    let broad = annotation_work("authorization-work-broad", 2_000);

    assert!(narrow.0 > 0, "the ledger counts the commit's authorization");
    assert_eq!(broad, narrow);
}
