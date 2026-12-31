//! A small read and a small commit cost the same beside ten parts with
//! 256 KiB meshes kept outside their rows as beside a hundred, after one,
//! ten or a hundred checkpoints and a cold reopen, when both homes hold a
//! hundred parts. Beside a tenth of the rows, ten parts all spilled, the
//! warm commits still cost the same; a cold read's path down the rows
//! grows with their number however small they are, and that growth is
//! printed and checked to be the rows' alone. The first commit after the
//! reopen is measured apart from the warm ones. Every blob chunk is
//! corrupted before any of it, so a read or a commit that opened one, an
//! object record included, would fail rather than cost more.

use std::path::PathBuf;

use cad_graph_court::{allocations_during, Allocated};
use worth_query_decl::EntityRef;
use worth_query_host::{Home, SnapshotRead};
use worth_query_open::{DirectoryMode, RamDisk, RamMedia};
use worth_query_ops::MediaCounterSnapshot;

use super::program::{
    corrupt_blob_files, corrupt_blobs, directory, open, principal, text, AssemblyPart, Parts,
    ENGINEER, MIB,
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
    let before = worth_query_ops::OpsHome::new(home).media_counters();
    let (_, allocated) = allocations_during(work);
    let moved = worth_query_ops::OpsHome::new(home)
        .media_counters()
        .since(&before);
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
pub(super) fn small_costs(
    disk: &Disk,
    parts: usize,
    spilled: usize,
    mesh: usize,
) -> Vec<[Cost; 4]> {
    let home = disk.open(true);
    let engineer = principal(&home, "engineer", ENGINEER);
    let session = home.session(engineer).unwrap();
    let name = |i: usize| text::<64>(&format!("{i:064}"));
    let mut meshed: Vec<EntityRef<AssemblyPart>> = Vec::with_capacity(parts);
    let step = (PER_COMMIT / mesh).max(1);
    for start in (0..parts).step_by(step) {
        let end = (start + step).min(parts);
        meshed.extend(
            super::program::run_action(
                &session,
                super::program::InsertPartsRange {
                    start: start as u32,
                    end: end as u32,
                    spilled: spilled as u32,
                    mesh_len: mesh as u32,
                    inline_len: INLINE as u32,
                },
            )
            .unwrap(),
        );
    }
    let quote = super::program::run_action(
        &session,
        super::program::InsertQuote {
            name: name(0),
            fill: 7,
            len: 64,
        },
    )
    .unwrap();
    drop(session);
    let (mut home, mut taken) = (home, 0);
    let mut costs = Vec::new();
    for behind in BEHIND {
        let session = home.session(engineer).unwrap();
        while taken < behind {
            super::program::run_action(
                &session,
                super::program::SetQuoteName {
                    quote,
                    name: name(taken),
                },
            )
            .unwrap();
            worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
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
        let renamed = |i: usize| name((RUN + 1) * (1 + behind) + i);
        let cold = measure(&home, || {
            super::program::run_action(
                &session,
                super::program::SetQuoteName {
                    quote,
                    name: renamed(RUN),
                },
            )
            .unwrap();
        });
        let commit = measure(&home, || {
            for i in 0..RUN {
                super::program::run_action(
                    &session,
                    super::program::SetQuoteName {
                        quote,
                        name: renamed(i),
                    },
                )
                .unwrap();
            }
        });
        let part = meshed[parts / 2];
        let beside = measure(&home, || {
            for i in 0..RUN {
                super::program::run_action(
                    &session,
                    super::program::SetPartName {
                        part,
                        name: renamed(i),
                    },
                )
                .unwrap();
            }
        });
        println!("{parts} parts, {spilled} spilled, behind {behind}: view {read:?}, cold commit {cold:?}, warm commits {commit:?}, beside {beside:?}");
        costs.push([read, cold, commit, beside]);
    }
    costs
}

/// Whether `wide` is within 1.1 times `narrow`, and `slack` more.
fn within(wide: u64, narrow: u64, slack: u64) -> bool {
    wide * 10 <= narrow * 11 + slack * 10
}

/// What one page read past another costs: where a commit's rows and its
/// place in the commit graph land depends on ids, and so whether a leaf
/// was already read; a release build shows it on warm commits too.
const PAGE: Cost = Cost {
    allocated: Allocated {
        count: 32,
        bytes: 8 << 10,
    },
    ops: 1,
    read_bytes: 4 << 10,
};

/// What a commit step after a reopen may cost past another home's: a new
/// commit's hashed id is looked up in a cold leaf of the commit graph, and a
/// home that has not yet located a page in that 128-slot CoW `WIBL` leaf group
/// also reads that 4 KiB index block. Both follow the id alone (100 incremental
/// checkpoints span ~10 leaf groups), and one mesh chunk is eight times this.
const PLACED: Cost = Cost {
    ops: 2,
    read_bytes: 8 << 10,
    ..PAGE
};

/// `wide` within 1.1 times `narrow`, and `slack` more, on every axis.
fn alike(seen: &str, narrow: &Cost, wide: &Cost, slack: &Cost) {
    let (allocated, slacked) = (&wide.allocated, &slack.allocated);
    let narrowed = &narrow.allocated;
    assert!(
        within(allocated.count, narrowed.count, slacked.count),
        "{seen}"
    );
    assert!(
        within(allocated.bytes, narrowed.bytes, slacked.bytes),
        "{seen}"
    );
    assert!(within(wide.ops, narrow.ops, slack.ops), "{seen}");
    assert!(
        within(wide.read_bytes, narrow.read_bytes, slack.read_bytes),
        "{seen}"
    );
    assert!(wide.read_bytes < ROWS_ALONE, "{seen}");
}

const STEPS: [&str; 4] = [
    "view",
    "cold commit",
    "warm commits",
    "commits beside a mesh",
];

/// The 10x home `wide` against `fixed`, as many rows with a tenth of the
/// spilled meshes, and against `narrow`, a tenth of the rows, every one
/// spilled. Beside as many rows, ten times the meshes cost within 1.1x on
/// every axis, and one page more at most by placement, which commit steps
/// may also have to locate in an uncached 4 KiB CoW index leaf block
/// ([`PLACED`]). Beside a tenth of the rows, warm commits still cost within
/// 1.1x and [`PLACED`]; a cold read's path down the rows' P-trees grows with
/// their number (Spec 526's 1.1x holds with the rows fixed), so `wide` is
/// checked to cost what `fixed` costs there, never less than `narrow` by more
/// than a page, and the growth is printed for the record.
pub(super) fn assert_scaling(narrow: &[[Cost; 4]], fixed: &[[Cost; 4]], wide: &[[Cost; 4]]) {
    for (at, behind) in BEHIND.iter().enumerate() {
        for (step, name) in STEPS.iter().enumerate() {
            let (narrow, fixed, wide) = (&narrow[at][step], &fixed[at][step], &wide[at][step]);
            let seen = format!("{name} behind {behind}: {narrow:?} / {fixed:?} / {wide:?}");
            let slack = if matches!(step, 1 | 2) {
                &PLACED
            } else {
                &PAGE
            };
            alike(&seen, fixed, wide, slack);
            if step == 2 {
                alike(&seen, narrow, wide, slack);
            } else {
                assert!(wide.ops + slack.ops >= narrow.ops, "{seen}");
                let ratio = |wide: u64, narrow: u64| wide * 100 / narrow.max(1);
                println!(
                    "{name} behind {behind}: 10x rows cost {}% of the allocations, {}% of the media operations",
                    ratio(wide.allocated.count, narrow.allocated.count),
                    ratio(wide.ops, narrow.ops),
                );
            }
        }
    }
}

#[test]
fn small_reads_and_commits_grow_with_the_rows_and_never_with_spilled_meshes() {
    let ram = || Disk::Ram(RamDisk::new());
    let narrow = small_costs(&ram(), PARTS / 10, PARTS / 10, MESH);
    let fixed = small_costs(&ram(), PARTS, PARTS / 10, MESH);
    let wide = small_costs(&ram(), PARTS, PARTS, MESH);
    assert_scaling(&narrow, &fixed, &wide);
}
