//! Children keep their key order, and a cascade stays whole, across a cold
//! Directory reopen before or after it.
use std::path::PathBuf;
use worth_query_host::facade::admission::authenticated_principal::WorthQueryAdmissionClock;
use worth_query_host::facade::primary_graph::WorthQueryOwnedRelationRefusal as Refusal;
use worth_query_host::facade::WorthQueryHomeCloseOptions;

use super::handler::observed;
use super::program::open;
use super::schema::Verb;
use super::Desk;

fn temp_home_path(label: &str) -> PathBuf {
    let mut path =
        PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("owned-children-{label}"));
    path.set_extension(std::process::id().to_string());
    let _ = std::fs::remove_dir_all(&path);
    path
}

#[test]
fn children_list_in_one_key_order_before_and_after_a_cold_reopen() {
    let path = temp_home_path("ordering");
    let clock = WorthQueryAdmissionClock::system();
    let desk = Desk {
        home: open(&path, &clock),
        clock: clock.clone(),
    };
    desk.add(1, &["m", "c", "z"]).unwrap();
    desk.add(2, &["only"]).unwrap();
    desk.add(1, &["a", "q"]).unwrap();
    let rename = Verb::Rename {
        from: "m".to_owned(),
        to: "b".to_owned(),
    };
    desk.edit(1, rename).unwrap();
    let warm = desk.lists(1);
    assert_eq!(warm, ["a", "b", "c", "q", "z"]);
    desk.home
        .close_with(WorthQueryHomeCloseOptions::DEFAULT)
        .expect("Home closes")
        .reclaim();

    let desk = Desk {
        home: open(&path, &clock),
        clock,
    };
    assert_eq!(desk.lists(1), warm);
    assert!(desk.holds(1, "b"));
    assert!(!desk.holds(1, "m"));
    assert_eq!(desk.lists(2), ["only"]);
    desk.home
        .close_with(WorthQueryHomeCloseOptions::DEFAULT)
        .expect("Home closes")
        .reclaim();
    std::fs::remove_dir_all(path).unwrap();
}

#[test]
fn a_reopened_home_cascades_over_children_it_did_not_create() {
    let path = temp_home_path("cold-cascade");
    let clock = WorthQueryAdmissionClock::system();
    let desk = Desk {
        home: open(&path, &clock),
        clock: clock.clone(),
    };
    let keys = || vec!["p1".to_owned(), "p2".to_owned()];
    for sketch in [1, 2] {
        let add = Verb::Add {
            keys: keys(),
            marked: true,
        };
        desk.edit(sketch, add).unwrap();
    }
    let key = "p2".to_owned();
    desk.edit(2, Verb::Use { key }).unwrap();
    desk.home
        .close_with(WorthQueryHomeCloseOptions::DEFAULT)
        .expect("Home closes")
        .reclaim();

    let desk = Desk {
        home: open(&path, &clock),
        clock,
    };
    // Nothing but the deletions has touched either closure since the open.
    let denial = desk.edit(2, Verb::DeleteSketch).unwrap_err();
    assert!(
        matches!(
            denial.owned_relation(),
            Some(Refusal::DeletionRestricted { .. })
        ),
        "{denial:?}"
    );
    desk.edit(1, Verb::DeleteSketch).unwrap();
    desk.edit(2, Verb::Census { keys: keys() }).unwrap();
    assert_eq!((observed().elements, observed().marks), (2, 2));
    assert_eq!(desk.lists(2), keys());
    desk.edit(1, Verb::List).unwrap_err();
    desk.home
        .close_with(WorthQueryHomeCloseOptions::DEFAULT)
        .expect("Home closes")
        .reclaim();
    std::fs::remove_dir_all(path).unwrap();
}

#[test]
fn a_committed_cascade_stays_whole_across_a_cold_reopen() {
    let path = temp_home_path("cascade");
    let clock = WorthQueryAdmissionClock::system();
    let desk = Desk {
        home: open(&path, &clock),
        clock: clock.clone(),
    };
    let keys = || vec!["p1".to_owned(), "p2".to_owned()];
    let add = Verb::Add {
        keys: keys(),
        marked: true,
    };
    desk.edit(1, add).unwrap();
    desk.add(2, &["kept"]).unwrap();
    desk.edit(1, Verb::DeleteSketch).unwrap();
    desk.home
        .close_with(WorthQueryHomeCloseOptions::DEFAULT)
        .expect("Home closes")
        .reclaim();

    let desk = Desk {
        home: open(&path, &clock),
        clock,
    };
    desk.edit(2, Verb::Census { keys: keys() }).unwrap();
    assert_eq!((observed().elements, observed().marks), (0, 0));
    assert_eq!(desk.lists(2), ["kept"]);
    // The freed keys still collide and release like any others.
    desk.add(2, &["p1"]).unwrap();
    desk.add(2, &["p1"]).unwrap_err();
    desk.home
        .close_with(WorthQueryHomeCloseOptions::DEFAULT)
        .expect("Home closes")
        .reclaim();
    std::fs::remove_dir_all(path).unwrap();
}
