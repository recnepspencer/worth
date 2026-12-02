//! Seeded stockrooms through Semantic Git's hard histories on each medium, each
//! a trace of specs/quint/semantic_git/SemanticGitTrace.qnt.
//!
//! The model's World commits are numbered in the order the Home makes them, so a
//! revert names the merge it undoes by that number.
use worth_dst::DstRunner;
use worth_query_host::facade::branches::{CherryPickParent, CommitProvenanceKind, ConflictKind};

use super::merge_undo_court::head_commit;
use super::reviewing::head;
use super::*;
use crate::semantic_git_trace::{answered, reopened, run, Held, Took};

/// The bolt's shelf and title, by the model's values of `a` and `b`.
const SHELVES: [&str; 3] = ["A1", "B1", "C1"];
const TITLES: [&str; 3] = ["bolt", "bolt one", "bolt two"];
/// One request key, used on both branches.
const SHIPMENT: u64 = 1 << 41;

fn index(values: &[&str; 3], value: &str) -> i64 {
    let at = values.iter().position(|named| *named == value);
    at.expect("a value the model names") as i64
}

/// The reply, and what `branches` then hold of the bolt.
fn held(room: &Stockroom, branches: &[(&'static str, Branch)], reply: &'static str) -> Held {
    let mut held = Held::reply(reply);
    for (name, branch) in branches {
        let bolt = room.item(*branch, "bolt").expect("the bolt");
        held.a.insert(name, index(&SHELVES, &bolt.shelf));
        held.b.insert(name, index(&TITLES, &bolt.title));
        held.counter.insert(name, bolt.on_hand - 100);
    }
    held
}

fn both(room: &Stockroom) -> [(&'static str, Branch); 2] {
    [("main", room.main()), ("eco", room.branch("eco"))]
}

fn edit(branch: &'static str, change: &'static str, value: i64) -> Took {
    let took = "Edit";
    Took {
        took,
        branch,
        change,
        value,
        ..Took::default()
    }
}

fn propose(who: &'static str, branch: &'static str, other: &'static str) -> Took {
    let took = "Propose";
    Took {
        took,
        branch,
        other,
        who,
        ..Took::default()
    }
}

fn publish(who: &'static str, branch: &'static str) -> Took {
    let (took, change) = ("Step", "publish");
    Took {
        took,
        branch,
        who,
        change,
        ..Took::default()
    }
}

/// A merge decided and made at once is the model's proposal and publication.
fn traced_merge(runner: &mut DstRunner, room: &Stockroom, into: &'static str, reply: &'static str) {
    let from = if into == "main" { "eco" } else { "main" };
    answered(runner, propose("r1", into, from), Held::default());
    answered(runner, publish("r1", into), held(room, &both(room), reply));
}

fn reshelve(room: &Stockroom, runner: &mut DstRunner, name: &'static str, shelf: i64) {
    let branch = if name == "main" {
        room.main()
    } else {
        room.branch("eco")
    };
    room.edit(
        branch,
        "bolt",
        Edit::Reshelve(SHELVES[shelf as usize].to_owned()),
    );
    answered(
        runner,
        edit(name, "a", shelf),
        held(room, &both(room), "Committed"),
    );
}

fn retitle(room: &Stockroom, runner: &mut DstRunner, name: &'static str, title: i64) {
    let branch = if name == "main" {
        room.main()
    } else {
        room.branch("eco")
    };
    room.edit(
        branch,
        "bolt",
        Edit::Retitle(TITLES[title as usize].to_owned()),
    );
    answered(
        runner,
        edit(name, "b", title),
        held(room, &both(room), "Committed"),
    );
}

fn cut_eco(room: &Stockroom, runner: &mut DstRunner) {
    room.cut(room.main(), "eco");
    let took = Took {
        took: "CreateBranch",
        ..Took::default()
    };
    answered(runner, took, held(room, &both(room), "Created"));
}

/// A Directory Home closes and opens what it recorded; a Memory Home goes on.
fn reopen(room: Stockroom, runner: &mut DstRunner) -> Stockroom {
    if room.path.is_none() {
        return room;
    }
    let room = room.reopened();
    reopened(runner, held(&room, &both(&room), "Reopened"));
    room
}

/// Each run of `scenario` on a Memory Home and on a Directory Home.
fn traced(name: &str, seeds: [u64; 2], scenario: fn(Stockroom, &mut DstRunner)) {
    for seed in seeds {
        for (medium, path) in [("memory", None), ("directory", Some(home_path(name)))] {
            let room = Stockroom::open(path, 0);
            run(&format!("{name}_{medium}_{seed}"), seed, |runner| {
                scenario(room, runner)
            });
        }
    }
}

/// Two merges cross, so a later merge of the branches has two bases. Where the
/// bases part on the shelf the merge conflicts; where every base agrees it merges.
fn criss_cross(room: Stockroom, runner: &mut DstRunner) {
    let shelf = 1 + runner.rng().below(2) as i64;
    let title = 1 + runner.rng().below(2) as i64;
    cut_eco(&room, runner);
    reshelve(&room, runner, "main", shelf);
    retitle(&room, runner, "eco", title);
    // Each branch merges the other's earlier head, held as a branch of its own.
    let (main, eco) = (room.main(), room.branch("eco"));
    let (old_eco, old_main) = (room.cut(eco, "old-eco"), room.cut(main, "old-main"));
    answered(runner, propose("r1", "main", "eco"), Held::default());
    answered(runner, propose("r2", "eco", "main"), Held::default());
    room.merged(main, old_eco);
    answered(
        runner,
        publish("r1", "main"),
        held(&room, &both(&room), "Merged"),
    );
    room.merged(eco, old_main);
    answered(
        runner,
        publish("r2", "eco"),
        held(&room, &both(&room), "Merged"),
    );
    let room = reopen(room, runner);

    reshelve(&room, runner, "eco", 3 - shelf);
    let conflicts = room.conflicts(room.main(), room.branch("eco"));
    let [conflict] = conflicts.as_slice() else {
        panic!("the shelf conflicts: {conflicts:?}");
    };
    assert_eq!(conflict.kind(), ConflictKind::BothModified);
    assert!(conflict.bases_disagree(), "the two bases part");
    traced_merge(runner, &room, "main", "BothModified");

    reshelve(&room, runner, "eco", shelf);
    room.edit_with_key(room.main(), "bolt", Edit::Receive(-1), SHIPMENT);
    answered(
        runner,
        edit("main", "ship", 1),
        held(&room, &both(&room), "Committed"),
    );
    let merged = room.merged(room.main(), room.branch("eco"));
    assert_eq!(
        merged.bases().len(),
        2,
        "neither base is an ancestor of the other"
    );
    traced_merge(runner, &room, "main", "Merged");
    assert_eq!(room.on_hand(room.main(), "bolt"), 99);
}

/// A revert undoes a merge; merging its source again is refused until the undone
/// merge is reapplied by choice.
fn undone_merge(room: Stockroom, runner: &mut DstRunner) {
    let shelf = 1 + runner.rng().below(2) as i64;
    let title = 1 + runner.rng().below(2) as i64;
    cut_eco(&room, runner);
    retitle(&room, runner, "eco", title);
    reshelve(&room, runner, "main", shelf);
    room.merged(room.main(), room.branch("eco"));
    traced_merge(runner, &room, "main", "Merged");

    let main = room.main();
    let merge = head_commit(&room, main);
    let at = head(&room, main);
    room.session()
        .branches()
        .revert_commit(
            main,
            at,
            &RefSpec::Commit(merge),
            CherryPickParent::Mainline(0),
        )
        .expect("the merge reverts");
    let took = Took {
        took: "Revert",
        branch: "main",
        id: 3,
        ..Took::default()
    };
    answered(runner, took, held(&room, &both(&room), "revert"));
    assert_eq!(room.item(main, "bolt").unwrap().title, "bolt");
    let room = reopen(room, runner);

    let refused = room.preview(room.main(), room.branch("eco")).unwrap_err();
    let BranchDenial::PreviouslyUndoneMerge { undo_commit } = refused else {
        panic!("the source stands undone: {refused:?}");
    };
    traced_merge(runner, &room, "main", "PreviouslyUndoneMerge");
    let (main, at) = (room.main(), head(&room, room.main()));
    let reapplied = room
        .session()
        .branches()
        .reapply_undone_merge(main, at, &undo_commit);
    assert!(
        matches!(reapplied, Ok(MergeOutcome::Merged { .. })),
        "{reapplied:?}"
    );
    let took = Took {
        took: "Reapply",
        branch: "main",
        id: 1,
        ..Took::default()
    };
    answered(runner, took, held(&room, &both(&room), "reapply"));
}

/// A merge decided before its target moved is refused Moved, and one request key
/// on two branches is two shipments.
fn moved_and_shipped(room: Stockroom, runner: &mut DstRunner) {
    let shelf = 1 + runner.rng().below(2) as i64;
    let title = 1 + runner.rng().below(2) as i64;
    cut_eco(&room, runner);
    reshelve(&room, runner, "eco", shelf);
    let (main, eco) = (room.main(), room.branch("eco"));
    let Ok(PreviewOutcome::Preview(preview)) = room.preview(main, eco) else {
        panic!("the preview decides");
    };
    answered(runner, propose("r1", "main", "eco"), Held::default());
    retitle(&room, runner, "main", title);
    let refused =
        room.session()
            .branches()
            .merge(main, eco, preview.review().expect("a whole preview"));
    assert!(matches!(refused, Err(BranchDenial::Moved)), "{refused:?}");
    answered(
        runner,
        publish("r1", "main"),
        held(&room, &both(&room), "Moved"),
    );

    for (name, branch) in [("main", main), ("eco", eco)] {
        room.edit_with_key(branch, "bolt", Edit::Receive(-1), SHIPMENT);
        answered(
            runner,
            edit(name, "ship", 1),
            held(&room, &both(&room), "Committed"),
        );
    }
    let room = reopen(room, runner);
    room.merged(room.main(), room.branch("eco"));
    traced_merge(runner, &room, "main", "Merged");
    assert_eq!(
        room.on_hand(room.main(), "bolt"),
        98,
        "one key, two shipments"
    );
}

/// M = merge(main, eco), then eco takes main. eco is only M's second parent, so it
/// takes a merge commit of its own rather than moving to M.
fn second_parent_only(room: Stockroom, runner: &mut DstRunner) {
    let shelf = 1 + runner.rng().below(2) as i64;
    let title = 1 + runner.rng().below(2) as i64;
    cut_eco(&room, runner);
    retitle(&room, runner, "eco", title);
    reshelve(&room, runner, "main", shelf);
    room.merged(room.main(), room.branch("eco"));
    traced_merge(runner, &room, "main", "Merged");
    room.merged(room.branch("eco"), room.main());
    traced_merge(runner, &room, "eco", "Merged");
    let room = reopen(room, runner);
    let (main, eco) = (room.main(), room.branch("eco"));
    assert_ne!(
        head_commit(&room, eco),
        head_commit(&room, main),
        "not a fast-forward to M"
    );
    let made = room
        .session()
        .branches()
        .commit_provenance(eco, &head_commit(&room, eco));
    let made = made
        .expect("the head's provenance reads")
        .map(|made| made.kind);
    assert_eq!(made, Some(CommitProvenanceKind::Merge));
}

#[test]
fn seeded_criss_crosses_merge_only_what_every_base_agrees_on() {
    traced("criss_cross", [3, 8], criss_cross);
}

#[test]
fn seeded_undone_merges_stay_undone_until_reapplied() {
    traced("undone_merge", [5, 13], undone_merge);
}

#[test]
fn seeded_moved_targets_refuse_and_shipments_under_one_key_both_count() {
    traced("moved_and_shipped", [21, 34], moved_and_shipped);
}

#[test]
fn seeded_second_parent_merges_keep_the_first_parent_history() {
    traced("second_parent_only", [55, 89], second_parent_only);
}
