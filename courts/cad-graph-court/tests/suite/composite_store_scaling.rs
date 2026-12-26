//! Synthetic composite placement scaling court: reproduces the 1->25
//! large-batch commit + `Home::checkpoint` + cold-open small-read pattern on
//! real `FsMedia` with co-disclosure edges, indexes, and derived outputs.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use cad_graph_court::allocations_during;
use worth_query_decl::{
    worth_program, BoundedString, BranchAuthorization, EntityRef, InlineBytes, RebacPolicy,
    WorthAction, WorthBinaryValue, WorthManagedIndex, WorthProducer, WorthQuery, WorthSchema,
};
use worth_query_host::{
    Ability, Acted, CursorKey, DirectoryMode, EntityId, Error, Grant, GrantTarget, Home,
    HomeConfig, HomeId, ManualClock, Rights, Run, ScopeKey, Session, Timestamp, Unproduced, MAIN,
};

const HOME: HomeId = HomeId::from_bytes([0x5C; 16]);
const ROOTS: usize = 25;
const PARTS_PER_ROOT: usize = 120;

#[derive(Clone, Debug, PartialEq, WorthSchema)]
#[worth(entity = "comp.plugin")]
pub struct Plugin {
    pub name: BoundedString<64>,
    pub version: BoundedString<32>,
}

#[derive(Clone, Debug, PartialEq, WorthSchema)]
#[worth(entity = "comp.root")]
pub struct AssemblyRoot {
    pub slug: BoundedString<64>,
    pub revision: u32,
}

#[derive(Clone, Debug, PartialEq, WorthSchema)]
#[worth(entity = "comp.part", disclosed_with = AssemblyRoot)]
pub struct CompositePart {
    pub root: EntityRef<AssemblyRoot>,
    pub name: BoundedString<64>,
    pub geom: InlineBytes<4096>,
}

#[derive(Clone, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(namespace = "comp.metrics")]
pub struct PartMetrics {
    pub checksum: u64,
    pub summary: BoundedString<128>,
}

#[derive(WorthSchema)]
#[worth(relation = "comp.mates", from = CompositePart, to = CompositePart)]
pub struct Mates;

#[derive(WorthManagedIndex)]
#[worth(index = "comp.plugins_by_name", on = Plugin, ordered(name))]
pub struct PluginsByName;

#[derive(WorthManagedIndex)]
#[worth(index = "comp.parts_by_name", on = CompositePart, ordered(name))]
pub struct PartsByName;

#[derive(WorthQuery)]
#[worth(query = "comp.list_plugins", from = Plugin, public, order_by(name))]
pub struct ListPlugins;

#[derive(WorthProducer)]
#[worth(
    producer = "comp.part_metrics",
    evaluation = fresh,
    output = PartMetrics,
    reads(CompositePart, AssemblyRoot),
    required
)]
pub struct PartMetricsProducer;

#[derive(WorthAction)]
#[worth(
    action = "comp.place",
    writes(Plugin, AssemblyRoot, CompositePart, Mates)
)]
pub struct Place {}

worth_program! {
    pub struct CompositeProgram;
    name: "comp.program",
    version: 1,
    entities: [Plugin, AssemblyRoot, CompositePart],
    relations: [Mates],
    indexes: [PluginsByName, PartsByName],
    queries: [ListPlugins],
    actions: [Place],
    producers: [PartMetricsProducer],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn config() -> HomeConfig {
    let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(1_000_000)));
    HomeConfig::new(HOME, clock, CursorKey::new([0x5D; 32])).with_max_commit_bytes(64 << 20)
}

fn open_dir(dir: &Path, mode: DirectoryMode) -> Home<CompositeProgram> {
    Home::<CompositeProgram>::directory(dir, mode, config())
        .produce::<PartMetricsProducer, CompositePart>(|reads, id| {
            let name = reads.field(id, CompositePart::NAME)?;
            let geom = reads.field(id, CompositePart::GEOM)?;
            let sum = geom
                .as_bytes()
                .iter()
                .fold(0u64, |acc, &b| acc.wrapping_add(u64::from(b)));
            let summary = BoundedString::new(format!("ok:{}:{}", name.as_str(), sum))
                .map_err(|_| Unproduced::refused("summary overflow"))?;
            Ok(PartMetrics {
                checksum: sum,
                summary,
            })
        })
        .open()
        .unwrap()
        .0
}

fn setup_principal(home: &Home<CompositeProgram>) -> EntityId {
    use Ability::{Commit, Delete, Enter, Fork, Merge, Read, ReadSensitive, Write};
    let gov = home.governance();
    let who = gov.register_principal(b"engineer").unwrap();
    let rights = Rights::of(&[
        Read,
        ReadSensitive,
        Write,
        Merge,
        Delete,
        Enter,
        Fork,
        Commit,
    ]);
    for (label, target) in [
        ("eng-scope", GrantTarget::Scope(ScopeKey::DEFAULT)),
        ("eng-main", GrantTarget::Branch(MAIN)),
    ] {
        let id = gov.grant_id(label.as_bytes());
        gov.grant(&Grant::allow(id, who, rights, target)).unwrap();
    }
    who
}

fn act<T>(
    session: &Session<CompositeProgram>,
    write: impl FnMut(&mut worth_query_host::Draft<'_, CompositeProgram, Place>) -> Result<T, Error>,
) -> T {
    session
        .act::<Place, _>(Run::Fresh, session.principal(), None, write)
        .and_then(Acted::executed)
        .unwrap()
        .0
}

fn dir_size(path: &Path) -> u64 {
    fs::read_dir(path).map_or(0, |it| {
        it.flatten()
            .map(|e| {
                let p = e.path();
                if p.is_dir() {
                    dir_size(&p)
                } else {
                    e.metadata().map_or(0, |m| m.len())
                }
            })
            .sum()
    })
}

fn page_index_stats(dir: &Path) -> (u64, u64, u64, u64, u64) {
    let mut indexes: Vec<_> = fs::read_dir(dir.join("pages"))
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("index-"))
        .collect();
    indexes.sort_by_key(|e| e.file_name());
    let bytes = fs::read(indexes.last().unwrap().path()).unwrap();
    assert_eq!(&bytes[..8], b"WRSTPIX3");
    let u64_at = |b: &[u8], o: usize| u64::from_le_bytes(b[o..o + 8].try_into().unwrap());
    let u32_at = |b: &[u8], o: usize| u32::from_le_bytes(b[o..o + 4].try_into().unwrap());
    let (count, arena, root_bid, height) = (
        u64_at(&bytes, 8),
        u64_at(&bytes, 56),
        u64_at(&bytes, 64),
        u32_at(&bytes, 88),
    );
    let blocks =
        fs::read(dir.join("pages").join(format!("blocks-{arena:016x}.dat"))).unwrap_or_default();
    let (mut live, mut free, mut payload, mut stack) = (0u64, 0u64, 0u64, vec![(root_bid, height)]);
    while let Some((bid, h)) = stack.pop() {
        if h == 0 || bid == u64::MAX {
            continue;
        }
        let blk = &blocks[usize::try_from(bid).unwrap() * 4096..][..4096];
        if h == 1 {
            assert_eq!(&blk[..4], b"WIBL");
            for i in 0..u32_at(blk, 4) as usize {
                let ls = u32_at(blk, 32 + i * 24 + 8);
                if ls & (1 << 31) == 0 {
                    free += 1;
                } else {
                    live += 1;
                    payload += u64::from(ls & !(1 << 31));
                }
            }
        } else {
            assert_eq!(&blk[..4], b"WIBI");
            let n = u16::from_le_bytes(blk[6..8].try_into().unwrap()) as usize;
            for i in 0..n {
                let child = u64_at(blk, 32 + i * 16);
                if child != u64::MAX {
                    stack.push((child, h - 1));
                }
            }
        }
    }
    (
        bytes.len() as u64 + blocks.len() as u64,
        count,
        live,
        free,
        payload,
    )
}

fn scratch(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join("composite-store-scaling")
        .join(name);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[derive(Clone, Copy, Default)]
struct Sample {
    commit_alloc_kb: u64,
    diff_alloc_kb: u64,
    raw_open_alloc_kb: u64,
    raw_open_read_kb: u64,
    open_alloc_kb: u64,
    open_read_kb: u64,
    slots_kb: u64,
    free_slots: u64,
}

#[test]
fn composite_placement_scales_flat_across_25_roots() {
    let dir = scratch("scaling-25");
    let engineer = {
        let home = open_dir(&dir, DirectoryMode::CreateOnly);
        let who = setup_principal(&home);
        let session = home.session(who).unwrap();
        act(&session, |d| {
            for i in 0..3 {
                d.insert(Plugin {
                    name: BoundedString::new(format!("plugin-{i}")).unwrap(),
                    version: BoundedString::new("1.0.0").unwrap(),
                })?;
            }
            Ok(())
        });
        drop(session);
        home.checkpoint().unwrap();
        home.close().unwrap();
        who
    };

    println!(
        "k | commit_alloc_kb | diff_alloc_kb | open_alloc_kb | open_read_kb | slots_kb | index_kb | wal_kb | total_kb"
    );
    let (mut s1, mut s10, mut s25) = (Sample::default(), Sample::default(), Sample::default());
    for k in 1..=ROOTS {
        let home = open_dir(&dir, DirectoryMode::ExistingOnly);
        let session = home.session(engineer).unwrap();
        let before = session.pin().unwrap();

        let (_, commit_alloc) = allocations_during(|| {
            act(&session, |d| {
                let root = d.insert(AssemblyRoot {
                    slug: BoundedString::new(format!("u{k}")).unwrap(),
                    revision: k as u32,
                })?;
                let mut parts = Vec::with_capacity(PARTS_PER_ROOT);
                for p in 0..PARTS_PER_ROOT {
                    let mut buf = vec![0u8; 1024];
                    for (idx, b) in buf.iter_mut().enumerate() {
                        *b = ((k * 31 + p * 17 + idx) & 0xff) as u8;
                    }
                    let part = d.insert(CompositePart {
                        root,
                        name: BoundedString::new(format!("u{k}-part-{p:04}")).unwrap(),
                        geom: InlineBytes::new(buf)?,
                    })?;
                    parts.push(part);
                }
                for w in parts.windows(2) {
                    d.relate::<Mates>(w[0], w[1])?;
                }
                Ok(())
            });
        });

        let after = session.pin().unwrap();
        let ((edges, rows), diff_alloc) = allocations_during(|| {
            let e = after.edge_diff_from(&before).unwrap();
            let r = after.diff_from(&before).unwrap();
            (e, r)
        });
        assert_eq!(edges.len(), PARTS_PER_ROOT - 1);
        assert_eq!(rows.len(), 1 + PARTS_PER_ROOT);

        drop(after);
        drop(before);
        drop(session);

        home.checkpoint().unwrap();
        home.close().unwrap();
        drop(home);

        // Cold reopen + tiny read (like `plugin list`)
        let ((count, raw_r, raw_a, open_read_bytes), open_alloc) = allocations_during(|| {
            let (home, a_open) = allocations_during(|| open_dir(&dir, DirectoryMode::ExistingOnly));
            let r_open = home.media_counters().read_bytes;
            let session = home.session(engineer).unwrap();
            let pin = session.pin().unwrap();
            let found = pin.query(ListPlugins).unwrap().rows().len();
            let reads = home.media_counters().read_bytes;
            drop(pin);
            drop(session);
            home.close().unwrap();
            (found, r_open / 1024, a_open.bytes / 1024, reads)
        });
        assert_eq!(count, 3);

        let slots_kb = fs::metadata(dir.join("pages/slots.dat")).map_or(0, |m| m.len()) / 1024;
        let (idx_b, total_s, live_s, free_s, payload_b) = page_index_stats(&dir);
        let sample = Sample {
            commit_alloc_kb: commit_alloc.bytes / 1024,
            diff_alloc_kb: diff_alloc.bytes / 1024,
            raw_open_alloc_kb: raw_a,
            raw_open_read_kb: raw_r,
            open_alloc_kb: open_alloc.bytes / 1024,
            open_read_kb: open_read_bytes / 1024,
            slots_kb,
            free_slots: free_s,
        };
        match k {
            1 => s1 = sample,
            10 => s10 = sample,
            25 => s25 = sample,
            _ => {}
        }
        if matches!(k, 1 | 2 | 3 | 5 | 10 | 15 | 20 | 25) {
            let index_kb = idx_b / 1024;
            let wal_kb = dir_size(&dir.join("wal")) / 1024;
            let total_kb = dir_size(&dir) / 1024;
            println!(
                "{k:>2} | {:>15} | {:>13} | {:>13} | {:>12} | {slots_kb:>8} | {index_kb:>8} | {wal_kb:>6} | {total_kb:>8} | raw_open=({raw_r}KB,{raw_a}KB) slots={total_s}(live={live_s},free={free_s},pay={}KB)",
                sample.commit_alloc_kb,
                sample.diff_alloc_kb,
                sample.open_alloc_kb,
                sample.open_read_kb,
                payload_b / 1024,
            );
        }
    }

    // 1. O(delta) edge + row diff (before: 56x blowup to 165,017 KB at k=25).
    assert!(
        s25.diff_alloc_kb * 10 <= s1.diff_alloc_kb * 12,
        "diff allocations grew with store size: k=1 {} KB vs k=25 {} KB",
        s1.diff_alloc_kb,
        s25.diff_alloc_kb
    );
    // 2. Bounded commit allocations under S8-independent 63-bit EntityId derivation
    //    (sublinear O(delta * log N) growth from k=10 to k=25, never O(N)).
    assert!(
        s25.commit_alloc_kb <= 40_000 && s25.commit_alloc_kb * 10 <= s10.commit_alloc_kb * 14,
        "commit allocations grew beyond O(delta * log N): k=1 {} KB, k=10 {} KB, k=25 {} KB",
        s1.commit_alloc_kb,
        s10.commit_alloc_kb,
        s25.commit_alloc_kb
    );
    // 3. CommitWrite v8 deduplication eliminates duplicate inline payload copies
    //    (before on origin/master: 36,912 KB at k=25; R3: 33,512 KB).
    assert!(
        s25.slots_kb <= 35_000,
        "slots.dat bloated to {} KB (expected <= 35,000 KB with CommitWrite v8 dedup)",
        s25.slots_kb
    );
    let marginal_kb = (s25.slots_kb - s10.slots_kb) / 15;
    assert!(
        marginal_kb <= 1_600,
        "marginal slots.dat growth per root was {marginal_kb} KB (expected <= 1,600 KB)"
    );
    assert!(
        s25.free_slots <= 400,
        "too many un-reclaimed free slots at k=25: {}",
        s25.free_slots
    );
    // 4. O(1) cold store open & bounded small read (before: 453 KB read, 3,054 KB alloc).
    assert!(
        s25.raw_open_read_kb <= 8 && s25.raw_open_alloc_kb <= s1.raw_open_alloc_kb + 16,
        "raw Home::open scaled with store size: k=1 ({}KB,{}KB) vs k=25 ({}KB,{}KB)",
        s1.raw_open_read_kb,
        s1.raw_open_alloc_kb,
        s25.raw_open_read_kb,
        s25.raw_open_alloc_kb
    );
    assert!(
        s25.open_read_kb <= 128 && s25.open_alloc_kb <= 1_536,
        "cold open + small read scaled unexpectedly: read={} KB, alloc={} KB",
        s25.open_read_kb,
        s25.open_alloc_kb
    );
}
