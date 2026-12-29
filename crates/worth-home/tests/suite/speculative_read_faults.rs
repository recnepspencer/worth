//! A page that fails to read once, at points all through a commit speculating
//! across ranks. The commit may refuse, or recover and publish. It never
//! publishes a rank computed from a probe an earlier rank had moved.
use std::io;
use std::sync::{Arc, Mutex};

use worth_authz::{FieldPolicy, RebacPolicy};
use worth_exec::ExecutionRequestPolicy;
use worth_home::Home;
use worth_id::EntityId;
use worth_relational::{DerivedDecl, DerivedOutput, IndexDecl, IndexQuery, Schema, Tx, MAIN};
use worth_store::{
    AchievedDurability, Error, Media, MediaCounterObserver, MediaOp, RamDisk, RamMedia,
    ReaderExclusion, SharedCachePool, StorageBudgetEnvelope, SyncStrength, WriterLease,
};
use worth_value::Value;

use super::co_disclosure_world::{int, tables, CELL, CELLS, NAMED, POINTS, SHEET, VALUE, WALKED};
use super::fixture::{clock, config, SCOPE};

type Page = (String, u64);

#[derive(Default)]
struct Reads {
    last: Page,
    /// Whether a producer has run: no rank is speculated on before one.
    settling: bool,
    /// The page to fail, and how many reads of it settling is left to the
    /// failure.
    failing: Option<(Page, u32)>,
}

struct FailingRead {
    inner: RamMedia,
    reads: Arc<Mutex<Reads>>,
}

impl FailingRead {
    fn fails(&self, name: &str, offset: u64) -> bool {
        let mut reads = self.reads.lock().unwrap();
        reads.last = (name.to_owned(), offset);
        let Reads {
            last,
            settling,
            failing,
        } = &mut *reads;
        let armed = failing
            .as_mut()
            .filter(|(page, _)| *settling && page == last);
        let Some((_, left)) = armed else {
            return false;
        };
        *left -= 1;
        *left == 0 && failing.take().is_some()
    }
}

impl Media for FailingRead {
    fn read_range(&self, name: &str, offset: u64, len: usize) -> Result<Vec<u8>, Error> {
        if name.starts_with("pages/") && self.fails(name, offset) {
            return Err(Error::Media {
                op: MediaOp::Read,
                name: name.to_owned(),
                kind: io::ErrorKind::Other,
                detail: "transient read".to_owned(),
            });
        }
        self.inner.read_range(name, offset, len)
    }
    fn lock(&self) -> Result<WriterLease, Error> {
        self.inner.lock()
    }
    fn exclude_readers(&self, name: &str) -> Result<Option<ReaderExclusion>, Error> {
        self.inner.exclude_readers(name)
    }
    fn write_at(&self, name: &str, offset: u64, bytes: &[u8]) -> Result<(), Error> {
        self.inner.write_at(name, offset, bytes)
    }
    fn append(&self, name: &str, bytes: &[u8]) -> Result<u64, Error> {
        self.inner.append(name, bytes)
    }
    fn sync(&self, name: &str, strength: SyncStrength) -> Result<AchievedDurability, Error> {
        self.inner.sync(name, strength)
    }
    fn sync_namespace(&self, dir: &str) -> Result<(), Error> {
        self.inner.sync_namespace(dir)
    }
    fn atomic_replace(&self, name: &str, bytes: &[u8]) -> Result<(), Error> {
        self.inner.atomic_replace(name, bytes)
    }
    fn truncate(&self, name: &str, len: u64) -> Result<(), Error> {
        self.inner.truncate(name, len)
    }
    fn remove(&self, name: &str) -> Result<(), Error> {
        self.inner.remove(name)
    }
    fn list(&self, dir: &str) -> Result<Vec<String>, Error> {
        self.inner.list(dir)
    }
    fn stat(&self, name: &str) -> Result<Option<u64>, Error> {
        self.inner.stat(name)
    }
    fn observer(&self) -> MediaCounterObserver {
        self.inner.observer()
    }
}

const SHIFT: i64 = 1_000_000;
/// What the ranks of a sheet hold before and after the commit.
const PLACED: [i64; 3] = [100, 50, 70];
const MOVED: [i64; 3] = [1, 50, 71];

fn tag(cell: EntityId) -> i64 {
    i64::try_from(cell.slot() % 999_983).unwrap()
}

/// Each cell publishes its value above the tag of the earlier cell that
/// published least, which it learns from the index alone.
fn schema(reads: &Arc<Mutex<Reads>>) -> Schema {
    let running = reads.clone();
    let (rank, order) = DerivedDecl::rank_index(CELL, NAMED, FieldPolicy::Open);
    let place = DerivedDecl::tracked(WALKED, move |reads, cell| {
        running.lock().unwrap().settling = true;
        let fields = reads.get(cell, VALUE)?;
        let Some([Value::Int(value)]) = fields.as_deref() else {
            return Ok(DerivedOutput::Absent);
        };
        let sheet = reads.follow(cell, POINTS, 0)?.unwrap();
        let least = IndexQuery::Neighbor {
            key: Value::Int(0).ordered_key().unwrap(),
            end: None,
            inclusive: true,
            predecessor: false,
        };
        let hits = reads.probe_earlier(sheet, WALKED, least)?;
        let below = hits.first().map_or(0, |&hit| tag(hit));
        Ok(DerivedOutput::Inline(int(value * SHIFT + below)))
    });
    CELLS
        .declare(tables())
        .policy(CELLS.inherited(RebacPolicy::new()))
        .aspect(rank)
        .derived(order.footprint(NAMED, |cell| {
            let [Value::UInt(rank)] = cell else { panic!() };
            Ok(worth_value::Footprint::Keys(vec![*rank]).into())
        }))
        .derived(place.ranked_auto(NAMED, POINTS, &[], &[]).reads_indexes())
        .index(IndexDecl::Ordered {
            aspect: WALKED,
            field: 0,
        })
        .partition_index(WALKED, POINTS)
        .build()
        .unwrap()
}

fn open(disk: &RamDisk, reads: &Arc<Mutex<Reads>>) -> Home {
    let media = FailingRead {
        inner: RamMedia::new(disk),
        reads: reads.clone(),
    };
    // One page to each shard: what a stage just read is soon read again.
    let budget = StorageBudgetEnvelope::new(64 << 10, 0, 32 << 10, 4 << 20).unwrap();
    let config = config(&clock())
        .cache_pool(SharedCachePool::new(budget))
        .workers(ExecutionRequestPolicy::Automatic(4.try_into().unwrap()));
    Home::open(media, schema(reads), config).unwrap().0
}

/// Sheets and their cells take more pages than the cache holds: what a rank
/// read to settle is read again to tell the next what it moved. Every read
/// repeats the whole commit, so the world is no larger than that takes.
const SHEETS: usize = 14;
const FILLERS: u64 = 40;
/// A sheet whose page settling comes back to some seventy times. A commit
/// that took a failed read for nothing moved published a stale probe at a
/// dozen of them in a row, so failing every third read cannot pass them by.
const SWEPT: usize = 4;
const STRIDE: usize = 3;

/// What every cell of a sheet must publish, by rank.
fn placed(cells: &[EntityId; 3], values: [i64; 3]) -> Vec<i64> {
    let mut placed: Vec<i64> = Vec::new();
    for value in values {
        let least = (0..placed.len()).min_by_key(|&at| placed[at]);
        placed.push(value * SHIFT + least.map_or(0, |at| tag(cells[at])));
    }
    placed
}

fn sheet_of_ranks(tx: &mut Tx, values: [i64; 3]) -> Result<[EntityId; 3], worth_relational::Error> {
    let sheet = tx.create_owner(SHEET, SCOPE)?;
    let mut cells = Vec::new();
    for rank in 1..=FILLERS {
        let cell = tx.create_child(CELL, sheet)?;
        tx.put(cell, POINTS, vec![Value::Entity(sheet)])?;
        tx.put(cell, NAMED, vec![Value::UInt(rank)])?;
        cells.push(cell);
    }
    let ranked = [cells[0], cells[1], cells[2]];
    for (cell, value) in ranked.into_iter().zip(values) {
        tx.put(cell, VALUE, int(value))?;
    }
    Ok(ranked)
}

/// A disk of its own holding what `from` holds.
fn copy(from: &RamDisk) -> RamDisk {
    let to = RamDisk::new();
    let (source, target) = (RamMedia::new(from), RamMedia::new(&to));
    let mut pending = source.list("").unwrap();
    while let Some(name) = pending.pop() {
        match from.contents(&name) {
            Some(bytes) => target.atomic_replace(&name, &bytes).unwrap(),
            None => pending.extend(
                (source.list(&name).unwrap().into_iter()).map(|entry| format!("{name}/{entry}")),
            ),
        }
    }
    to
}

/// The page naming where `cell` is placed.
fn page_of(disk: &RamDisk, cell: EntityId) -> Page {
    let reads = Arc::default();
    let home = open(disk, &reads);
    assert!(home.begin(MAIN, None).unwrap().exists(cell).unwrap());
    let last = &mut reads.lock().unwrap().last;
    std::mem::take(last)
}

/// Moves every sheet's first rank below its second, with the third running
/// beside it, while read `nth` of `page` since a producer first ran fails.
/// Answers whether the commit published, or `None` once it reads the page
/// fewer times.
fn attempt(disk: &RamDisk, sheets: &[[EntityId; 3]], page: Page, nth: u32) -> Option<bool> {
    let reads = Arc::default();
    let home = open(disk, &reads);
    reads.lock().unwrap().failing = Some((page, nth));
    let commit = home.act(MAIN, |tx| {
        sheets.iter().try_for_each(|cells| {
            tx.put(cells[0], VALUE, int(MOVED[0]))?;
            tx.put(cells[2], VALUE, int(MOVED[2]))
        })
    });
    let fired = reads.lock().unwrap().failing.take().is_none();
    let values = if commit.is_ok() { MOVED } else { PLACED };
    let mut tx = home.begin(MAIN, None).unwrap();
    for cells in sheets {
        let found = cells.map(|cell| tx.get(cell, WALKED).unwrap().unwrap());
        let expected: Vec<_> = placed(cells, values).into_iter().map(int).collect();
        assert_eq!(found.to_vec(), expected, "read {nth}");
    }
    fired.then_some(commit.is_ok())
}

#[test]
fn a_failed_read_never_lets_a_stale_probe_into_a_commit() {
    let disk = RamDisk::new();
    let home = open(&disk, &Arc::default());
    let (sheets, _) = home
        .act(MAIN, |tx| {
            (0..SHEETS)
                .map(|_| sheet_of_ranks(tx, PLACED))
                .collect::<Result<Vec<_>, _>>()
        })
        .unwrap();
    home.checkpoint().unwrap();
    drop(home);
    let page = page_of(&copy(&disk), sheets[SWEPT][0]);
    let outcomes: Vec<bool> = (1..)
        .step_by(STRIDE)
        .map_while(|nth| attempt(&copy(&disk), &sheets, page.clone(), nth))
        .collect();
    let refused = outcomes.iter().filter(|published| !**published).count();
    assert!(refused > 10, "{refused} of {} refused", outcomes.len());
}
