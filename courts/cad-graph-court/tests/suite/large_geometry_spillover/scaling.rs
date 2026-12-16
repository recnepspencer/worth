//! A small read and a small commit cost the same beside ten parts with
//! 256 KiB meshes kept outside their rows as beside a hundred, after one,
//! ten or a hundred checkpoints and a cold reopen. Both homes hold a
//! hundred parts, the rest with 64 B meshes in their rows, so only the
//! spilled bytes differ: a cold read's path down the rows grows with their
//! number however small they are. Every blob chunk is corrupted before
//! any of it, so a read or a commit that opened one, an object record
//! included, would fail rather than cost more.

use std::path::PathBuf;

use cad_graph_court::{allocations_during, Allocated};
use worth_query_decl::{EntityRef, InlineBytes};
use worth_query_host::{DirectoryMode, Home, MediaCounterSnapshot, RamDisk, RamMedia};

use super::program::{
    corrupt_blob_files, corrupt_blobs, directory, edit, open, principal, shell, text, AssemblyPart,
    Parts, Quote, ENGINEER, MIB,
};

/// A spilled mesh in the fast suite: four 64 KiB blob chunks.
const MESH: usize = 256 << 10;
/// A mesh kept in its part's row.
const INLINE: usize = 64;
/// The parts each home holds.
const PARTS: usize = 100;
/// The checkpoints each measurement is taken behind.
const BEHIND: [usize; 3] = [1, 10, 100];
/// Less than one blob chunk: what a small read or run of commits may move.
const ROWS_ALONE: u64 = 64 << 10;
/// The small commits measured together. A new commit's id decides which
/// leaf of the commit graph it is looked up in, and whether that leaf was
/// already read; the ids differ between homes whatever their meshes, so
/// one commit alone may read a page more or less by placement.
const RUN: usize = 10;
/// The mesh bytes one commit inserts at most, under the home's 64 MiB.
const PER_COMMIT: usize = 48 * MIB;

/// Where a measured home lives: in memory for the fast suite, in a
/// directory for the release gate's gibibytes.
pub(super) enum Disk {
    Ram(RamDisk),
    Dir(PathBuf),
}

impl Disk {
    fn open(&self, fresh: bool) -> Home<Parts> {
        match self {
            Self::Ram(disk) => open(RamMedia::new(disk)),
            Self::Dir(dir) if fresh => directory(dir, DirectoryMode::CreateOnly),
            Self::Dir(dir) => directory(dir, DirectoryMode::ExistingOnly),
        }
    }

    fn corrupt(&self) -> usize {
        match self {
            Self::Ram(disk) => corrupt_blobs(disk),
            Self::Dir(dir) => corrupt_blob_files(dir),
        }
    }
}

/// What one small operation cost: this thread's allocations, and the
/// media operations and bytes read.
#[derive(Debug)]
pub(super) struct Cost {
    allocated: Allocated,
    ops: u64,
    read_bytes: u64,
}

fn ops(moved: &MediaCounterSnapshot) -> u64 {
    moved.reads + moved.writes + moved.syncs() + moved.atomic_replaces + moved.removals
}

fn measure<T>(home: &Home<Parts>, work: impl FnOnce() -> T) -> Cost {
    let before = home.media_counters();
    let (_, allocated) = allocations_during(work);
    let moved = home.media_counters().since(&before);
    Cost {
        allocated,
        ops: ops(&moved),
        read_bytes: moved.read_bytes,
    }
}

/// A home on `disk` of [`PARTS`] parts, `spilled` of them with `mesh`-byte
/// meshes, and one small quote, measured cold behind each of [`BEHIND`]
/// checkpoints: a 64 B view of the quote, a [`RUN`] of 64 B renames of
/// it, and one of a part beside its spilled mesh.
pub(super) fn small_costs(disk: &Disk, spilled: usize, mesh: usize) -> Vec<[Cost; 3]> {
    let home = disk.open(true);
    let engineer = principal(&home, "engineer", ENGINEER);
    let session = home.session(engineer).unwrap();
    let name = |i: usize| text::<64>(&format!("{i:064}"));
    let len = |at: usize| {
        if at.is_multiple_of(PARTS / spilled) {
            mesh
        } else {
            INLINE
        }
    };
    let mut meshed: Vec<EntityRef<AssemblyPart>> = Vec::with_capacity(PARTS);
    for batch in (0..PARTS)
        .collect::<Vec<_>>()
        .chunks((PER_COMMIT / mesh).max(1))
    {
        meshed.extend(
            edit(&session, |d| {
                let mut ids = Vec::with_capacity(batch.len());
                for &at in batch {
                    let mesh = InlineBytes::new(shell(len(at), at as u64))?;
                    ids.push(d.insert(AssemblyPart {
                        name: name(at),
                        mesh,
                    })?);
                }
                Ok(ids)
            })
            .unwrap(),
        );
    }
    let cost = InlineBytes::new(vec![7; 64]).unwrap();
    let quote = edit(&session, |d| {
        d.insert(Quote {
            name: name(0),
            cost: cost.clone(),
        })
    })
    .unwrap();
    drop(session);
    let (mut home, mut taken) = (home, 0);
    let mut costs = Vec::new();
    for behind in BEHIND {
        let session = home.session(engineer).unwrap();
        while taken < behind {
            edit(&session, |d| d.set(quote, Quote::NAME, name(taken))).unwrap();
            home.checkpoint().unwrap();
            taken += 1;
        }
        drop(session);
        home.close().unwrap();
        drop(home);
        if behind == 1 {
            assert!(disk.corrupt() >= spilled * mesh.div_ceil(64 << 10));
        }
        home = disk.open(false);
        let session = home.session(engineer).unwrap();
        let pin = session.pin().unwrap();
        let read = measure(&home, || {
            assert_eq!(pin.view(quote).unwrap().name, name(taken - 1))
        });
        let renamed = |i: usize| name(RUN * (1 + behind) + i);
        let commit = measure(&home, || {
            for i in 0..RUN {
                edit(&session, |d| d.set(quote, Quote::NAME, renamed(i))).unwrap();
            }
        });
        let part = meshed[PARTS / 2];
        let beside = measure(&home, || {
            for i in 0..RUN {
                edit(&session, |d| d.set(part, AssemblyPart::NAME, renamed(i))).unwrap();
            }
        });
        costs.push([read, commit, beside]);
    }
    costs
}

/// Whether `wide` is within 1.1 times `narrow`.
fn within(wide: u64, narrow: u64) -> bool {
    wide * 10 <= narrow * 11
}

/// `wide` against `narrow`: within 1.1x on every axis, and never past
/// what the rows alone could move.
pub(super) fn assert_alike(narrow: &[[Cost; 3]], wide: &[[Cost; 3]]) {
    let steps = ["view", "commits", "commits beside a mesh"];
    for (behind, (narrow, wide)) in BEHIND.iter().zip(narrow.iter().zip(wide)) {
        for (step, (narrow, wide)) in steps.iter().zip(narrow.iter().zip(wide)) {
            let seen = format!("{step} behind {behind}: {narrow:?} vs {wide:?}");
            assert!(
                within(wide.allocated.count, narrow.allocated.count),
                "{seen}"
            );
            assert!(
                within(wide.allocated.bytes, narrow.allocated.bytes),
                "{seen}"
            );
            assert!(within(wide.ops, narrow.ops), "{seen}");
            assert!(wide.read_bytes < ROWS_ALONE, "{seen}");
        }
    }
}

#[test]
fn a_small_read_and_commit_cost_alike_beside_ten_or_a_hundred_spilled_meshes() {
    let narrow = small_costs(&Disk::Ram(RamDisk::new()), 10, MESH);
    let wide = small_costs(&Disk::Ram(RamDisk::new()), 100, MESH);
    assert_alike(&narrow, &wide);
}
