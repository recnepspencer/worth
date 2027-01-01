//! A CAD home's own transitions over derived solids: each one leaves every
//! solid bit-identical to what its solver derives, and a deleted part's
//! solid is reclaimed whole once nothing reads it.

use worth_query_decl::EntityRef;
use worth_query_host::{Home, PinnedSnapshot, Session, SnapshotRead, MAIN};
use worth_query_open::{DirectoryMode, RamDisk, RamMedia};
use worth_query_ops::{ReclaimLimits, ReclaimReport};

use super::program::{
    directory, feature_name, open, principal, run_action, scratch, sweep_solid, text,
    wrap_cut_solid, CutShells, DeleteCut, InsertNamedCut, InsertSweep, InsertWrapCut, Parts,
    ReviseCut, ReviseSweep, SweepFeature, SweepSolver, WrapCutFeature, WrapCutSolver, ENGINEER,
    FACES_PER_SLOT, SWEEP, WRAP_CUT,
};

/// The chunks a blob of a wrap cut's shell is kept in.
const CUT_CHUNKS: u64 = WRAP_CUT.div_ceil(64 << 10) as u64;

fn cut_of(pin: &PinnedSnapshot<Parts>, cut: EntityRef<WrapCutFeature>) -> (u32, u32) {
    let solid = pin.output::<WrapCutSolver>(cut).unwrap().unwrap();
    let row = pin.row(cut).unwrap();
    assert_eq!(solid, wrap_cut_solid(row.slot_count, row.revision));
    (row.slot_count, row.revision)
}

fn sweep_of(pin: &PinnedSnapshot<Parts>, part: EntityRef<SweepFeature>) -> u32 {
    let solid = pin.output::<SweepSolver>(part).unwrap().unwrap();
    assert_eq!(solid.shell_bytes.as_bytes().len(), SWEEP);
    let row = pin.row(part).unwrap();
    assert_eq!(solid, sweep_solid(row.lumens, row.revision));
    row.revision
}

fn revise(session: &Session<Parts>, cut: EntityRef<WrapCutFeature>, revision: u32) {
    run_action(session, ReviseCut { cut, revision }).unwrap();
}

fn reclaim(home: &Home<Parts>) -> ReclaimReport {
    let limits = ReclaimLimits::UNBOUNDED;
    worth_query_ops::OpsHome::new(home)
        .reclaim_within_budget(limits)
        .unwrap()
}

#[test]
fn derived_solids_read_back_bit_identical_across_reopen_fork_merge_and_history() {
    let dir = scratch("large-geometry-transitions");
    let home = directory(&dir, DirectoryMode::CreateOnly);
    let engineer = principal(&home, "engineer", ENGINEER);
    let session = home.session(engineer).unwrap();
    let part = run_action(
        &session,
        InsertSweep {
            name: text("sweep_3"),
        },
    )
    .unwrap();
    let cut = run_action(
        &session,
        InsertNamedCut {
            name: feature_name("wrap_cut_34"),
            slots: 34,
            note: text("34 slots"),
        },
    )
    .unwrap();
    let pin = session.pin().unwrap();
    let shell = pin.query(CutShells).unwrap().rows()[0].id().unwrap();
    let name = pin.follow(shell).unwrap();
    assert_eq!(pin.row(shell).unwrap().cut, cut);
    let solid = pin.output::<WrapCutSolver>(cut).unwrap().unwrap();
    assert_eq!(solid.shell_bytes.as_bytes().len(), WRAP_CUT);
    assert_eq!((cut_of(&pin, cut), sweep_of(&pin, part)), ((34, 0), 0));
    drop((pin, session));
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    drop(home);

    // Cold: nothing of either solid is in memory.
    let home = directory(&dir, DirectoryMode::ExistingOnly);
    let session = home.session(engineer).unwrap();
    let pin = session.pin().unwrap();
    let cold = pin.output::<WrapCutSolver>(cut).unwrap().unwrap();
    assert_eq!(cold.face_count, 34 * FACES_PER_SLOT);
    assert_eq!(cold, solid);
    let restored = pin.query(CutShells).unwrap().rows()[0].id().unwrap();
    assert_eq!(pin.follow(restored).unwrap(), name);
    assert_eq!(pin.row(restored).unwrap().cut, cut);
    drop(pin);

    // A sibling part lands on a fork while main revises the sweep.
    let branches = session.branches();
    let fork = branches.create("sibling").unwrap();
    branches.switch(fork).unwrap();
    let sibling = run_action(
        &session,
        InsertWrapCut {
            name: feature_name("sibling_30"),
            slots: 30,
        },
    )
    .unwrap();
    assert_eq!(cut_of(&session.pin().unwrap(), sibling), (30, 0));
    branches.switch(MAIN).unwrap();
    run_action(
        &session,
        ReviseSweep {
            sweep: part,
            revision: 1,
        },
    )
    .unwrap();
    assert!(!session.pin().unwrap().exists(sibling).unwrap());
    branches.merge_branch(fork, None, None).unwrap();
    let pin = session.pin().unwrap();
    assert_eq!(
        sweep_of(&pin, part),
        1,
        "main's revision survives the merge"
    );
    assert_eq!(cut_of(&pin, sibling), (30, 0), "the fork's part lands");
    assert_eq!(cut_of(&pin, cut), (34, 0));
    drop(pin);

    // Undo and redo move the wrap cut between its two solids.
    revise(&session, cut, 1);
    assert_eq!(cut_of(&session.pin().unwrap(), cut), (34, 1));
    session
        .history()
        .undo(&session.branch_head().unwrap())
        .unwrap();
    assert_eq!(cut_of(&session.pin().unwrap(), cut), (34, 0));
    session
        .history()
        .redo(&session.branch_head().unwrap())
        .unwrap();
    assert_eq!(cut_of(&session.pin().unwrap(), cut), (34, 1));
    drop(session);
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    drop(home);

    let home = directory(&dir, DirectoryMode::ExistingOnly);
    let pin = home.session(engineer).unwrap().pin().unwrap();
    assert_eq!(cut_of(&pin, cut), (34, 1));
    assert_eq!(cut_of(&pin, sibling), (30, 0));
    assert_eq!(sweep_of(&pin, part), 1);
    drop(pin);
    drop(home);
    let _ = std::fs::remove_dir_all(&dir);
}

/// History is kept whole, so a part deleted on a line some branch still
/// holds stays readable at its earlier commits. A part tried on a scrap
/// branch, revised and deleted there, is held by nothing once the branch
/// is deleted: both its solids go, to the last chunk.
#[test]
fn a_deleted_parts_derived_solids_are_reclaimed_to_their_last_chunk() {
    let disk = RamDisk::new();
    let home = open(RamMedia::new(&disk));
    let session = home
        .session(principal(&home, "engineer", ENGINEER))
        .unwrap();
    let kept = run_action(
        &session,
        InsertWrapCut {
            name: feature_name("kept_34"),
            slots: 34,
        },
    )
    .unwrap();
    let part = run_action(
        &session,
        InsertSweep {
            name: text("sweep_3"),
        },
    )
    .unwrap();
    let branches = session.branches();
    let scrap = branches.create("scrap").unwrap();
    branches.switch(scrap).unwrap();
    let gone = run_action(
        &session,
        InsertWrapCut {
            name: feature_name("gone_33"),
            slots: 33,
        },
    )
    .unwrap();
    revise(&session, gone, 1);
    assert_eq!(cut_of(&session.pin().unwrap(), gone), (33, 1));
    run_action(&session, DeleteCut { cut: gone }).unwrap();
    branches.switch(MAIN).unwrap();
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    assert_eq!(reclaim(&home), ReclaimReport::default(), "scrap reads both");

    branches.delete("scrap").unwrap();
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    let report = reclaim(&home);
    assert_eq!(
        (report.objects_removed, report.chunks_removed),
        (2, 2 * CUT_CHUNKS),
        "{report:?}"
    );
    assert!(report.bytes_removed >= 2 * WRAP_CUT as u64, "{report:?}");
    assert!(!report.more_remaining);
    assert_eq!(reclaim(&home), ReclaimReport::default());

    let pin = session.pin().unwrap();
    assert_eq!(cut_of(&pin, kept), (34, 0));
    assert_eq!(sweep_of(&pin, part), 0);
    assert!(!pin.exists(gone).unwrap());
}
