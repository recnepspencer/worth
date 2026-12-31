//! Release gates for a CAD home at closeout scale. Run with `cargo nextest
//! run --cargo-profile release -p cad-graph-court --test suite
//! --run-ignored only -E 'test(/large_geometry_spillover::cost::/)'
//! --no-capture`; the ceiling run prints what it records.

use std::process::Command;
use std::time::Duration;

use cad_graph_court::allocations_during;
use worth_query_decl::{EntityRef, InlineBytes};
use worth_query_host::{HomeId, SnapshotRead, MAIN};
use worth_query_open::{Clock, DirectoryMode, FsMedia, SystemClock};
use worth_query_ops::OpsDraftAdvancedExt;

use super::program::{
    config_of, directory, edit, principal, scratch, shell, sweep, sweep_solid, text, wrap_cut,
    wrap_cut_solid, AssemblyPart, PartNote, PartSheet, Quote, SweepSolver, WrapCutSolver, ENGINEER,
    MIB,
};
use super::scaling::{assert_scaling, small_costs, Disk};

/// A spilled mesh at release scale: ten make 200 MiB, a hundred 2 GiB.
const LARGE_MESH: usize = 20 * MIB;
/// The small rows of the ceiling home, and how many one commit inserts.
const ROWS: usize = 100_000;
const ROWS_PER_COMMIT: usize = 10_000;
/// The assembly's parts, each with a spilled mesh and a sheet in its row.
const PARTS: usize = 300;
const MESH: usize = 24 << 10;
const SHEET: usize = 1 << 10;
/// The checkpoints the ceiling home is reopened behind.
const CHECKPOINTS: usize = 100;
/// The small commits timed after the reopen.
const COMMITS: usize = 100;
const FORKED: HomeId = HomeId::from_bytes([0xCF; 16]);

#[test]
#[ignore = "release gate: 2 GiB of spilled meshes behind 100 checkpoints"]
fn two_gibibytes_of_spilled_meshes_cost_a_small_read_or_commit_nothing() {
    let (rows, one, ten) = (
        scratch("lgs-cost-1x-rows"),
        scratch("lgs-cost-1x"),
        scratch("lgs-cost-10x"),
    );
    let narrow = small_costs(&Disk::Dir(rows.clone()), 10, 10, LARGE_MESH);
    let fixed = small_costs(&Disk::Dir(one.clone()), 100, 10, LARGE_MESH);
    let wide = small_costs(&Disk::Dir(ten.clone()), 100, 100, LARGE_MESH);
    for dir in [rows, one, ten] {
        let _ = std::fs::remove_dir_all(dir);
    }
    assert_scaling(&narrow, &fixed, &wide);
}

/// This process's peak resident set, as the operating system reports it.
fn peak_resident_bytes() -> Option<u64> {
    if cfg!(windows) {
        let script = format!("(Get-Process -Id {}).PeakWorkingSet64", std::process::id());
        let out = Command::new("powershell")
            .args(["-NoProfile", "-Command", &script])
            .output()
            .ok()?;
        String::from_utf8(out.stdout).ok()?.trim().parse().ok()
    } else {
        let status = std::fs::read_to_string("/proc/self/status").ok()?;
        let line = status.lines().find(|line| line.starts_with("VmHWM:"))?;
        let kib: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
        Some(kib << 10)
    }
}

fn timed<T>(work: impl FnOnce() -> T) -> (T, Duration) {
    let clock = SystemClock::new();
    let started = clock.monotonic();
    let done = work();
    (done, clock.monotonic().saturating_duration_since(started))
}

#[test]
#[ignore = "release gate: 100k rows, a 300-part assembly and 45 MiB of derived solids"]
fn a_large_cad_home_records_its_reopen_fork_and_commit_ceiling() {
    let dir = scratch("lgs-cost-ceiling");
    let home = directory(&dir, DirectoryMode::CreateOnly);
    let engineer = principal(&home, "engineer", ENGINEER);
    let session = home.session(engineer).unwrap();
    let cost = InlineBytes::new(vec![7; 64]).unwrap();
    let mut quotes: Vec<EntityRef<Quote>> = Vec::with_capacity(ROWS);
    for batch in 0..ROWS / ROWS_PER_COMMIT {
        let rows = batch * ROWS_PER_COMMIT..(batch + 1) * ROWS_PER_COMMIT;
        quotes.extend(
            edit(&session, |d| {
                let mut ids = Vec::with_capacity(ROWS_PER_COMMIT);
                for at in rows.clone() {
                    let name = text(&format!("quote_{at}"));
                    ids.push(d.insert(Quote {
                        name,
                        cost: cost.clone(),
                    })?);
                }
                Ok(ids)
            })
            .unwrap(),
        );
    }
    // Both derived solids, the cut named and noted under its disclosure.
    let (swept, cut) = edit(&session, |d| {
        let swept = d.insert(sweep("sweep_3"))?;
        let cut = d.insert(wrap_cut("wrap_cut_34", 34))?;
        let (_name, _) = d.name_entity(cut, "cad.cut_names", b"wrap_cut_34")?;
        d.insert(PartNote {
            feature: cut,
            text: text("34 slots"),
        })?;
        Ok((swept, cut))
    })
    .unwrap();
    // The assembly lands on its own line, a sheet disclosed with each
    // part, and merges into a main that moved meanwhile.
    let branches = session.branches();
    let line = branches.create("assembly").unwrap();
    branches.switch(line).unwrap();
    let parts = edit(&session, |d| {
        let mut ids = Vec::with_capacity(PARTS);
        for at in 0..PARTS {
            let mesh = InlineBytes::new(shell(MESH, at as u64))?;
            let part = d.insert(AssemblyPart {
                name: text(&format!("part_{at}")),
                mesh,
            })?;
            let sheet = InlineBytes::new(shell(SHEET, (PARTS + at) as u64))?;
            d.insert(PartSheet { part, sheet })?;
            ids.push(part);
        }
        Ok(ids)
    })
    .unwrap();
    branches.switch(MAIN).unwrap();
    edit(&session, |d| d.set(quotes[0], Quote::NAME, text("moved"))).unwrap();
    branches.merge_branch(line, None, None).unwrap();
    for (at, quote) in quotes.iter().enumerate().take(CHECKPOINTS) {
        let name = text(&format!("renamed_{at}"));
        edit(&session, |d| d.set(*quote, Quote::NAME, name.clone())).unwrap();
        worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    }
    drop(session);
    home.close().unwrap();
    drop(home);

    let (home, reopen) = timed(|| directory(&dir, DirectoryMode::ExistingOnly));
    let session = home.session(engineer).unwrap();
    let pin = session.pin().unwrap();
    let solid = pin.output::<WrapCutSolver>(cut).unwrap().unwrap();
    assert_eq!(solid, wrap_cut_solid(34, 0));
    let solid = pin.output::<SweepSolver>(swept).unwrap().unwrap();
    assert_eq!(solid, sweep_solid(3, 0));
    assert!(parts.iter().all(|part| pin.exists(*part).unwrap()));
    let last = pin.view(quotes[ROWS - 1]).unwrap();
    assert_eq!(last.name, text(&format!("quote_{}", ROWS - 1)));
    drop(pin);

    let fork_dir = scratch("lgs-cost-ceiling-fork");
    let source = worth_query_ops::OpsHome::new(&home).media_counters();
    let (fork, forked) = timed(|| {
        let media = FsMedia::open(&fork_dir).unwrap();
        worth_query_ops::OpsHome::new(&home)
            .environment_fork(media, config_of(FORKED))
            .unwrap()
            .0
    });
    let pin = fork.session(engineer).unwrap().pin().unwrap();
    assert_eq!(
        pin.output::<WrapCutSolver>(cut).unwrap().unwrap(),
        wrap_cut_solid(34, 0)
    );
    // The fork copies every page its root reaches, history included.
    let copied = worth_query_ops::OpsHome::new(&fork).media_counters();
    let read = worth_query_ops::OpsHome::new(&home)
        .media_counters()
        .since(&source);
    // Pages go out in runs of adjacent slots and blobs in batches, so
    // writes follow the bytes, not the ~90k pages and 300 meshes; the
    // flushes are a fresh store's fixed ones (two manifests, the log's
    // three, three directories, the blob segment's create, sync and index,
    // the slots once and the page index), not one per blob or write-back.
    assert!(copied.writes <= 1_024, "{copied:?}");
    assert!(copied.syncs() <= 13, "{copied:?}");
    drop((pin, fork));
    let (_, branched) = timed(|| session.branches().create("probe").unwrap());

    let before = worth_query_ops::OpsHome::new(&home).media_counters();
    let ((_, allocated), committed) = timed(|| {
        allocations_during(|| {
            for (at, quote) in quotes.iter().enumerate().take(COMMITS) {
                let name = text(&format!("again_{at}"));
                edit(&session, |d| d.set(*quote, Quote::NAME, name.clone())).unwrap();
            }
        })
    });
    let moved = worth_query_ops::OpsHome::new(&home)
        .media_counters()
        .since(&before);
    let per = COMMITS as u64;
    let peak = peak_resident_bytes().map_or("unrecorded".to_owned(), |bytes| {
        format!("{} MiB", bytes / MIB as u64)
    });
    eprintln!(
        "ceiling: reopen {reopen:?}, environment fork {forked:?} \
         ({} writes / {} B / {} syncs, {} source reads / {} B), branch fork {branched:?}, \
         per commit {:?} / {} allocations / {} B allocated / {} B written / {} syncs, \
         peak resident {peak}",
        copied.writes,
        copied.write_bytes,
        copied.syncs(),
        read.reads,
        read.read_bytes,
        committed / COMMITS as u32,
        allocated.count / per,
        allocated.bytes / per,
        moved.write_bytes / per,
        moved.syncs() / per,
    );
    drop(session);
    drop(home);
    for dir in [dir, fork_dir] {
        let _ = std::fs::remove_dir_all(dir);
    }
}
