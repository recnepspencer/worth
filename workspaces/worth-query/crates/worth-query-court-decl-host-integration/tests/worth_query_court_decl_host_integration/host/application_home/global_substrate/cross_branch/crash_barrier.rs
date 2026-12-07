//! A Directory Home killed before or after a head move's journal bundle is
//! written reopens at exactly the state before or after the move, and its
//! journaled reachability agrees with the full cold rebuild.
use super::super::recovery::kill_when_ready;
use super::super::world::*;
use super::projection::PARK_BEFORE_PUBLICATION;
use super::{cut, enable, opened, referenced};
use serde::{Deserialize, Serialize};
use std::{fs, path::Path};

const BEFORE_CHILD: &str = "WORTH_CROSS_BRANCH_CRASH_BEFORE_PUBLICATION";
const AFTER_CHILD: &str = "WORTH_CROSS_BRANCH_CRASH_AFTER_PUBLICATION";

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Counts {
    left: usize,
    right: usize,
}

fn counts(world: &World) -> Counts {
    Counts {
        left: referenced(world, KEYS[0]),
        right: referenced(world, KEYS[1]),
    }
}

/// Opens a Directory Home with a cut branch whose holder may enable the left
/// grant. The Home stays open until the parent terminates the process.
fn prepared(path: &Path) -> &'static World {
    let world: &'static World = Box::leak(Box::new(opened(Some(path), true)));
    cut(world, BRANCH).unwrap();
    assert_eq!(counts(world), Counts { left: 0, right: 2 });
    world
}

fn holder(world: &World) -> Session<'_> {
    let owner = world.session(OWNER);
    let branch = owner
        .branches()
        .branch(&worth_query_host::facade::branches::BranchName::new(BRANCH).unwrap())
        .unwrap()
        .expect("the cut branch exists")
        .branch();
    world.session(BRANCH_ONLY).on_branch(branch)
}

fn module_test(name: &str) -> String {
    let module = module_path!().split_once("::").unwrap().1;
    format!("{module}::{name}")
}

fn reopened_counts(path: &Path) -> Counts {
    let reopened = opened(Some(path), false);
    reopened.assert_branches(&[BRANCH, PRIMARY]);
    counts(&reopened)
}

#[test]
fn a_crash_after_the_journal_bundle_reopens_with_the_published_move() {
    if let Some(path) = std::env::var_os(AFTER_CHILD) {
        let path = Path::new(&path);
        let world = prepared(path);
        enable(&holder(world), true).expect("one enabled grant fits");
        fs::write(path.with_extension("ready"), b"published").unwrap();
        loop {
            std::thread::park();
        }
    }
    let test = module_test("a_crash_after_the_journal_bundle_reopens_with_the_published_move");
    let (path, _) = kill_when_ready(&test, AFTER_CHILD);
    assert_eq!(reopened_counts(&path), Counts { left: 1, right: 2 });
}

#[test]
fn a_crash_before_the_journal_bundle_reopens_without_the_judged_move() {
    if let Some(path) = std::env::var_os(BEFORE_CHILD) {
        let path = Path::new(&path);
        let world = prepared(path);
        let holder = holder(world);
        *PARK_BEFORE_PUBLICATION.lock().unwrap() = Some(path.with_extension("ready"));
        let _ = enable(&holder, true);
        unreachable!("the World's judgment parks before the move publishes");
    }
    let test = module_test("a_crash_before_the_journal_bundle_reopens_without_the_judged_move");
    let (path, _) = kill_when_ready(&test, BEFORE_CHILD);
    assert_eq!(reopened_counts(&path), Counts { left: 0, right: 2 });
}
