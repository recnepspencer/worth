//! A memo answers the histories that hold its commit. Once none does it
//! can retire, but only on proof.

use super::*;

/// Three plates of main, the first persisted there, and all three again on
/// a `trial` branch, at a commit of its own.
fn trial(disk: &RamDisk, ran: &Ran) -> (Home<Press>, BranchId, Vec<Id>) {
    let home: Home<Press> = ran.open(disk, config());
    let presser = session(&home);
    let ids = plates(&presser, 3);
    persist(&home, &presser.pin().unwrap(), &ids[..1]);
    let trial = presser.branches().create("trial").unwrap();
    cut(&presser, trial, |d| d.insert(Plate { size: 9 }));
    persist(
        &home,
        &presser
            .pin_at(worth_query_host::PinTarget::Branch(trial))
            .unwrap(),
        &ids,
    );
    ran.take();
    (home, trial, ids)
}

#[test]
fn the_memos_of_a_deleted_branch_retire_and_leave_main_as_it_was() {
    let disk = RamDisk::new();
    let ran = Ran::default();
    let (home, _, ids) = trial(&disk, &ran);
    let presser = session(&home);
    let head = presser.pin().unwrap().commit();
    assert_eq!(
        retire(&home, WHOLE),
        step(4, 0),
        "both branches read theirs"
    );
    presser.branches().delete("trial").unwrap();
    assert_eq!(retire(&home, WHOLE), step(4, 3));
    drop(presser);

    let home: Home<Press> = ran.cold(&disk, home);
    let presser = session(&home);
    assert_eq!(retire(&home, WHOLE), step(1, 0));
    let pin = presser.pin().unwrap();
    assert_eq!(pin.commit(), head);
    assert_eq!(weights(&pin, &ids), [0, 1, 2]);
    assert_eq!(ran.take(), [1, 2], "main's own memo is warm");
    assert_eq!(sizes(&presser, &ids), [0, 1, 2]);
}

#[test]
fn merging_a_branch_does_not_keep_the_memos_only_its_readers_could_use() {
    let ran = Ran::default();
    let (home, trial, _) = trial(&RamDisk::new(), &ran);
    let branches = session(&home);
    let branches = branches.branches();
    branches.merge_branch(trial, None, None).unwrap();
    assert_eq!(retire(&home, WHOLE), step(4, 0));
    branches.delete("trial").unwrap();
    assert_eq!(retire(&home, WHOLE), step(4, 3));
}

#[test]
fn a_memo_whose_commit_came_back_through_a_merge_stays_warm() {
    let disk = RamDisk::new();
    let ran = Ran::default();
    let (home, trial, ids) = trial(&disk, &ran);
    let presser = session(&home);
    cut(&presser, MAIN, |d| d.insert(Plate { size: 50 }));
    persist(&home, &presser.pin().unwrap(), &ids);
    // The trial takes main in, then main moves to the trial's head: main's
    // earlier commit is now the second parent of its own head.
    presser.branches().switch(trial).unwrap();
    let merged = presser.branches().merge_branch(MAIN, None, None);
    let merged = merged.unwrap().commit();
    presser.branches().switch(MAIN).unwrap();
    let landed = presser.branches().merge_branch(trial, None, None);
    assert_eq!(landed.unwrap().commit(), merged);
    ran.take();
    assert_eq!(retire(&home, WHOLE), step(6, 0));
    drop(presser);

    let home: Home<Press> = ran.cold(&disk, home);
    let pin = session(&home).pin().unwrap();
    assert_eq!(weights(&pin, &ids), [0, 1, 2]);
    assert_eq!(ran.take(), NONE);
}

#[test]
fn a_memo_of_undone_work_stays_while_a_redo_can_reach_it() {
    let ran = Ran::default();
    let home: Home<Press> = ran.open(&RamDisk::new(), config());
    let presser = session(&home);
    let ids = plates(&presser, 1);
    cut(&presser, MAIN, |d| d.insert(Plate { size: 9 }));
    persist(&home, &presser.pin().unwrap(), &ids);
    ran.take();
    presser
        .history()
        .undo(&presser.branch_head().unwrap())
        .unwrap();
    assert_eq!(retire(&home, WHOLE), step(1, 0));
    presser
        .history()
        .redo(&presser.branch_head().unwrap())
        .unwrap();
    assert_eq!(weights(&presser.pin().unwrap(), &ids), [0]);
    assert_eq!(ran.take(), NONE);

    presser
        .history()
        .undo(&presser.branch_head().unwrap())
        .unwrap();
    cut(&presser, MAIN, |d| d.insert(Plate { size: 10 }));
    assert_eq!(retire(&home, WHOLE), step(1, 1), "main no longer holds it");
}

#[test]
fn a_commit_the_budget_cannot_decide_keeps_its_memo() {
    let ran = Ran::default();
    let home: Home<Press> = ran.open(&RamDisk::new(), config());
    let presser = session(&home);
    let ids = plates(&presser, 1);
    cut(&presser, MAIN, |d| d.insert(Plate { size: 9 }));
    persist(&home, &presser.pin().unwrap(), &ids);
    presser
        .history()
        .undo(&presser.branch_head().unwrap())
        .unwrap();
    for size in 100..108 {
        cut(&presser, MAIN, |d| d.insert(Plate { size }));
    }
    // Main's newer commits stand between its head and the undone one.
    for commits in [0, 1, 4] {
        let limits = MemoSweepLimits::new(1024, commits);
        assert_eq!(retire(&home, limits), step(1, 0), "{commits} commits read");
    }
    assert_eq!(retire(&home, MemoSweepLimits::new(1024, 64)), step(1, 1));
}

#[test]
fn a_step_reads_no_commit_its_limit_does_not_allow() {
    let disk = RamDisk::new();
    let ran = Ran::default();
    let home: Home<Press> = ran.open(&disk, config());
    let presser = session(&home);
    // Every memo names a commit of its own, none of them a branch's head.
    for name in ["left", "right"] {
        let branch = presser.branches().create(name).unwrap();
        for size in 0..200 {
            let id = cut(&presser, branch, |d| d.insert(Plate { size }));
            persist(
                &home,
                &presser
                    .pin_at(worth_query_host::PinTarget::Branch(branch))
                    .unwrap(),
                &[id],
            );
            // Keep history traversal distinguishable from reading the tagged
            // observations, even when the memo rows span more pages.
            cut(&presser, branch, |d| d.insert(Plate { size: 500 + size }));
        }
        cut(&presser, branch, |d| d.insert(Plate { size: 999 }));
    }
    drop(presser);
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    home.close().unwrap();
    drop(home);
    let reads = |commits| {
        let home: Home<Press> = ran.open(&disk, config());
        let before = worth_query_ops::OpsHome::new(&home).media_counters();
        let limits = MemoSweepLimits::new(1024, commits);
        assert_eq!(retire(&home, limits), step(400, 0));
        worth_query_ops::OpsHome::new(&home)
            .media_counters()
            .since(&before)
            .reads
    };
    let (rows, history) = (reads(0), reads(4096));
    assert!(
        rows * 3 < history,
        "{rows} of {history} reads for no commit"
    );
    let commit = reads(1) - rows;
    for commits in [2, 5, 10] {
        let spent = reads(commits) - rows;
        assert!(spent <= commits as u64 * commit, "{spent} for {commits}");
    }
}
