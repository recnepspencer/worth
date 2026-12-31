//! A 300-part assembly lands in one commit. Each part's mesh is kept
//! outside its row, and over 20 MiB of specification sheets are kept in
//! theirs, so the one commit both logs a chunked record and spills. One
//! undo takes the whole assembly back and one redo restores it; merged
//! into a main that moved meanwhile, it reads back whole after a
//! checkpoint and a cold reopen, and nothing of it is reclaimable.

use worth_query_decl::{EntityRef, InlineBytes};
use worth_query_host::{PinnedSnapshot, SnapshotRead, MAIN};
use worth_query_open::{RamDisk, RamMedia};
use worth_query_ops::{ReclaimLimits, ReclaimReport};

use super::bounds::logged;
use super::program::{
    edit, open, principal, shell, text, AssemblyPart, PartSheet, Parts, ENGINEER, MIB,
};

const PARTS: usize = 300;
const SHEETS_PER_PART: usize = 5;
/// A sheet: kept in its row, short of the 16 KiB that would spill it.
const SHEET: usize = 15_000;
/// A mesh: past the 16 KiB that spills it.
const MESH: usize = 24 << 10;

/// Each part and its sheets, every byte drawn from its own seed.
fn assembly() -> Vec<(AssemblyPart, Vec<Vec<u8>>)> {
    let seed = |part: usize, sheet: usize| (part * 16 + sheet) as u64;
    (0..PARTS)
        .map(|part| {
            let mesh = InlineBytes::new(shell(MESH, seed(part, 15))).unwrap();
            let row = AssemblyPart {
                name: text(&format!("part_{part}")),
                mesh,
            };
            let sheets = (0..SHEETS_PER_PART).map(|at| shell(SHEET, seed(part, at)));
            (row, sheets.collect())
        })
        .collect()
}

type Landed = Vec<(EntityRef<AssemblyPart>, Vec<EntityRef<PartSheet>>)>;

/// Whether `pin` holds the whole assembly as written, or none of it.
fn holds(pin: &PinnedSnapshot<Parts>, rows: &[(AssemblyPart, Vec<Vec<u8>>)], ids: &Landed) -> bool {
    let mut held = 0;
    for ((part, sheets), (id, sheet_ids)) in rows.iter().zip(ids) {
        if !pin.exists(*id).unwrap() {
            continue;
        }
        held += 1;
        assert_eq!(&pin.row(*id).unwrap(), part);
        for (sheet, sheet_id) in sheets.iter().zip(sheet_ids) {
            let row = pin.row(*sheet_id).unwrap();
            assert_eq!((row.part, row.sheet.as_bytes()), (*id, &sheet[..]));
        }
    }
    assert!(held == 0 || held == PARTS, "{held} of {PARTS} parts");
    held == PARTS
}

fn reclaim(home: &worth_query_host::Home<Parts>) -> ReclaimReport {
    let limits = ReclaimLimits::UNBOUNDED;
    worth_query_ops::OpsHome::new(home)
        .reclaim_within_budget(limits)
        .unwrap()
}

#[test]
fn a_300_part_assembly_lands_in_one_commit_and_survives_merge_checkpoint_and_reopen() {
    let rows = assembly();
    let disk = RamDisk::new();
    let home = open(RamMedia::new(&disk));
    let engineer = principal(&home, "engineer", ENGINEER);
    let session = home.session(engineer).unwrap();
    let branches = session.branches();
    let line = branches.create("assembly").unwrap();
    branches.switch(line).unwrap();
    let (head, log) = (session.pin().unwrap().commit(), logged(&disk));
    let ids: Landed = edit(&session, |d| {
        let mut ids = Vec::with_capacity(PARTS);
        for (part, sheets) in &rows {
            let id = d.insert(part.clone())?;
            let mut sheet_ids = Vec::with_capacity(sheets.len());
            for sheet in sheets {
                let sheet = InlineBytes::new(sheet.clone())?;
                sheet_ids.push(d.insert(PartSheet { part: id, sheet })?);
            }
            ids.push((id, sheet_ids));
        }
        Ok(ids)
    })
    .unwrap();
    let wrote = logged(&disk) - log;
    assert!(wrote > 20 * MIB as u64, "the sheets are logged: {wrote}");
    assert!(holds(&session.pin().unwrap(), &rows, &ids));

    // The commit is one step: undone, none of it is left; redone, all.
    session
        .history()
        .undo(&session.branch_head().unwrap())
        .unwrap();
    let undone = session.pin().unwrap();
    assert_eq!(undone.commit(), head);
    assert!(!holds(&undone, &rows, &ids));
    drop(undone);
    session
        .history()
        .redo(&session.branch_head().unwrap())
        .unwrap();
    assert!(holds(&session.pin().unwrap(), &rows, &ids));

    // Main moves meanwhile, so the merge is three-way.
    branches.switch(MAIN).unwrap();
    let bracket = AssemblyPart {
        name: text("bracket"),
        mesh: InlineBytes::new(shell(MESH, 1 << 20)).unwrap(),
    };
    let sibling = edit(&session, |d| d.insert(bracket.clone())).unwrap();
    branches.merge_branch(line, None, None).unwrap();
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    drop(session);
    home.close().unwrap();
    drop(home);

    let home = open(RamMedia::new(&disk));
    let pin = home.session(engineer).unwrap().pin().unwrap();
    assert!(holds(&pin, &rows, &ids), "read back cold");
    assert_eq!(pin.row(sibling).unwrap(), bracket);
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    assert_eq!(reclaim(&home), ReclaimReport::default());
}
