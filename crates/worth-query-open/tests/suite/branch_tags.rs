//! Tag writes compare the branch-local target inside the publication fence.

use std::sync::Barrier;
use worth_query_host::{Acted, CommitId, Run, Session, MAIN};
use worth_query_open::{RamDisk, RamMedia};
use worth_query_ops::OpsSessionBranchesExt;
use worth_query_ops::TagChange;

use super::fixture::{config, open_on, principal, Cad, EDITOR};

fn commit(session: &Session<Cad>, name: &str) -> CommitId {
    session
        .act(Run::fresh(crate::suite::fixture::InsertPart {
            scope: None,
            name: crate::suite::fixture::text(name),
            x: 1,
            y: 1,
        }))
        .and_then(Acted::executed)
        .unwrap();
    session.pin().unwrap().commit()
}

#[test]
fn competing_tag_moves_have_one_durable_winner_and_stale_deletes_never_land() {
    let disk = RamDisk::new();
    let home = open_on(RamMedia::new(&disk), config());
    let who = principal(&home, "editor", EDITOR);
    let editor = home.session(who).unwrap();
    let expected = commit(&editor, "base");
    let targets = [commit(&editor, "a"), commit(&editor, "b")];
    let branches = editor.branches();
    let mut winners = Vec::new();
    for slot in [0, 7, u32::MAX] {
        branches
            .change_tag(MAIN, slot, TagChange::Create(expected))
            .unwrap();
        let start = Barrier::new(2);
        let race = |to| {
            start.wait();
            branches.change_tag(MAIN, slot, TagChange::Move { expected, to })
        };
        let results = std::thread::scope(|s| {
            let a = s.spawn(|| race(targets[0]));
            let b = race(targets[1]);
            [a.join().unwrap(), b]
        });
        assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 1);
        let winner = targets[usize::from(results[0].is_err())];
        for err in results.into_iter().filter_map(Result::err) {
            assert_eq!(err.spec().code, "REL_TAG_MOVED");
        }
        for stale in [TagChange::Create(expected), TagChange::Delete { expected }] {
            assert_eq!(
                branches
                    .change_tag(MAIN, slot, stale)
                    .unwrap_err()
                    .spec()
                    .code,
                "REL_TAG_MOVED"
            );
        }
        winners.push((slot, winner));
    }
    drop(editor);
    home.close().unwrap();
    drop(home);
    let reopened = open_on(RamMedia::new(&disk), config());
    let editor = reopened.session(who).unwrap();
    let branches = editor.branches();
    for (slot, expected) in winners {
        assert_eq!(branches.tag(MAIN, slot).unwrap(), Some(expected));
        branches
            .change_tag(MAIN, slot, TagChange::Delete { expected })
            .unwrap();
        assert_eq!(branches.tag(MAIN, slot).unwrap(), None);
    }
}

#[test]
fn tags_cannot_name_commits_outside_the_branch_or_cross_branch_slots() {
    let home = open_on(RamMedia::new(&RamDisk::new()), config());
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let branches = editor.branches();
    let base = commit(&editor, "base");
    let fork = branches.create("fork").unwrap();
    let other = commit(&editor, "main");
    branches
        .change_tag(MAIN, 0, TagChange::Create(other))
        .unwrap();
    assert_eq!(branches.tag(fork, 0).unwrap(), None);
    for to in [other, CommitId::from_bytes([9; 32])] {
        let failure = branches
            .change_tag(fork, 0, TagChange::Create(to))
            .unwrap_err();
        assert_eq!(failure.spec().code, "REL_UNKNOWN_COMMIT");
    }
    branches
        .change_tag(fork, 0, TagChange::Create(base))
        .unwrap();
    assert_eq!(branches.tag(fork, 0).unwrap(), Some(base));
    assert_eq!(branches.tag(MAIN, 0).unwrap(), Some(other));
}

#[test]
fn reading_a_tag_does_not_grant_permission_to_change_it_or_bypass_protection() {
    let home = open_on(RamMedia::new(&RamDisk::new()), config());
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let view = home
        .session(super::fixture::entrant(&home, "reader"))
        .unwrap();
    let expected = commit(&editor, "base");
    let branches = editor.branches();
    branches
        .change_tag(MAIN, 0, TagChange::Create(expected))
        .unwrap();
    assert_eq!(view.branches().tag(MAIN, 0).unwrap(), Some(expected));
    assert!(view
        .branches()
        .change_tag(MAIN, 0, TagChange::Delete { expected })
        .is_err());
    assert_eq!(branches.tag(MAIN, 0).unwrap(), Some(expected));
    let protected = branches.create("release/stable").unwrap();
    assert!(branches
        .change_tag(protected, 0, TagChange::Create(expected))
        .is_err());
    assert_eq!(branches.tag(protected, 0).unwrap(), None);
}
