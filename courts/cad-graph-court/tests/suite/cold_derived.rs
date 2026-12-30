//! Count cold parts at the storage boundary, independently of producer runs
//! and of reads of commit, index and row trees.
mod moves;

use std::collections::BTreeSet;
use std::sync::atomic::Ordering;
use std::sync::Arc;

use cad_graph_court::slots::{SLOTS, SLOT_BYTES};
use cad_graph_court::{clock, config, reader, HOME};
use worth_home::{CommitOutcome, ForkNote, Home};
use worth_relational::{ConflictReason, DurabilityPolicy, Error, MAIN};
use worth_store::{
    AchievedDurability, Error as StoreError, Media, MediaCounterObserver, PageRef, RamDisk,
    RamMedia, Store, StoreConfig, SyncStrength,
};
use worth_value::{Clock, SystemClock};

use super::excel_derived::{
    chase, edit, home, int, int_of, on_sheet, sheet, shown, Calls, FLAG, FORMULA, RESULT, TARGET,
    VALUE,
};
use super::excel_moves::formulas;

struct Parts {
    root: PageRef,
    slots: Arc<BTreeSet<u64>>,
    nodes: usize,
}

// In a one-branch sheet the last manifest link is the parts root. Follow
// actual page links, including overflow chunks, without assuming tree shape.
fn parts(disk: &RamDisk) -> Parts {
    let (store, recovery) = Store::open(RamMedia::new(disk), StoreConfig::new(HOME)).unwrap();
    let pages = store.pages();
    let manifest = recovery.roots()[0];
    let root = *pages.children(manifest).unwrap().last().unwrap();
    let mut slots = BTreeSet::new();
    let mut pending = vec![root];
    let mut nodes = 0;
    while let Some(page) = pending.pop() {
        if slots.insert(page.slot()) {
            // Frame tag 2 is an overflow chunk, not a separate tree node.
            nodes += usize::from(pages.read(page).unwrap()[0] != 2);
            pending.extend(pages.children(page).unwrap());
        }
    }
    Parts {
        root,
        slots: Arc::new(slots),
        nodes,
    }
}

pub(super) struct CountSlots<M> {
    pub(super) inner: M,
    pub(super) slots: Arc<BTreeSet<u64>>,
    pub(super) loads: Calls,
}

fn reopen(disk: &RamDisk, calls: &Calls, parts: &Arc<Parts>, loads: &Calls) -> Home {
    let media = CountSlots {
        inner: RamMedia::new(disk),
        slots: parts.slots.clone(),
        loads: loads.clone(),
    };
    Home::open(media, sheet((calls, chase), None), config(&clock()))
        .unwrap()
        .0
}

impl<M: Media> Media for CountSlots<M> {
    fn lock(&self) -> Result<worth_store::WriterLease, StoreError> {
        self.inner.lock()
    }
    fn exclude_readers(
        &self,
        name: &str,
    ) -> Result<Option<worth_store::ReaderExclusion>, StoreError> {
        self.inner.exclude_readers(name)
    }

    fn read_range(&self, name: &str, offset: u64, len: usize) -> Result<Vec<u8>, StoreError> {
        if name == SLOTS && self.slots.contains(&(offset / SLOT_BYTES)) {
            self.loads.fetch_add(1, Ordering::SeqCst);
        }
        self.inner.read_range(name, offset, len)
    }
    fn write_at(&self, name: &str, offset: u64, bytes: &[u8]) -> Result<(), StoreError> {
        self.inner.write_at(name, offset, bytes)
    }
    fn append(&self, name: &str, bytes: &[u8]) -> Result<u64, StoreError> {
        self.inner.append(name, bytes)
    }
    fn sync(&self, name: &str, strength: SyncStrength) -> Result<AchievedDurability, StoreError> {
        self.inner.sync(name, strength)
    }
    fn sync_namespace(&self, dir: &str) -> Result<(), StoreError> {
        self.inner.sync_namespace(dir)
    }
    fn atomic_replace(&self, name: &str, bytes: &[u8]) -> Result<(), StoreError> {
        self.inner.atomic_replace(name, bytes)
    }
    fn truncate(&self, name: &str, len: u64) -> Result<(), StoreError> {
        self.inner.truncate(name, len)
    }
    fn remove(&self, name: &str) -> Result<(), StoreError> {
        self.inner.remove(name)
    }
    fn list(&self, dir: &str) -> Result<Vec<String>, StoreError> {
        self.inner.list(dir)
    }
    fn stat(&self, name: &str) -> Result<Option<u64>, StoreError> {
        self.inner.stat(name)
    }
    fn observer(&self) -> MediaCounterObserver {
        self.inner.observer()
    }
}

#[test]
fn unrelated_commits_keep_the_checkpointed_parts_cold_through_replay() {
    let disk = RamDisk::new();
    let (calls, loads) = (Calls::default(), Calls::default());
    let cells = {
        let first = home(sheet((&calls, chase), None), &disk);
        let cells = formulas(&first, 1_000);
        first.checkpoint().unwrap();
        cells
    };
    let (cell, formula) = cells[0];
    let pages = Arc::new(parts(&disk));
    assert!(pages.nodes > 1);
    calls.store(0, Ordering::SeqCst);
    {
        let cold = reopen(&disk, &calls, &pages, &loads);
        for value in 1..=10 {
            let receipt = edit(&cold, |tx| tx.put(formula, FLAG, int(value)));
            assert!(receipt.changed());
        }
        assert_eq!(loads.load(Ordering::SeqCst), 0);
    }
    {
        let replayed = reopen(&disk, &calls, &pages, &loads);
        assert_eq!(shown(&replayed, formula, FLAG), 10);
        replayed.checkpoint().unwrap();
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        assert_eq!(loads.load(Ordering::SeqCst), 0);
    }
    assert_eq!(parts(&disk).root, pages.root);
    {
        let cold = reopen(&disk, &calls, &pages, &loads);
        edit(&cold, |tx| tx.put(cell, VALUE, int(-5)));
        let loaded = loads.load(Ordering::SeqCst);
        assert!(loaded > 0 && loaded < pages.slots.len());
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert_eq!(shown(&cold, formula, RESULT), -5);
        cold.undo(&cold.expected_head(MAIN).unwrap(), None).unwrap();
        assert_eq!(shown(&cold, formula, RESULT), 1);
        cold.expected_head(MAIN)
            .and_then(|head| cold.redo(&head, &head, None))
            .unwrap();
        assert_eq!(shown(&cold, formula, RESULT), -5);
        for _ in 0..11 {
            cold.undo(&cold.expected_head(MAIN).unwrap(), None).unwrap();
        }
        cold.checkpoint().unwrap();
    }
    let restored = home(sheet((&calls, chase), None), &disk);
    assert_eq!(shown(&restored, formula, FLAG), 0);
    let mut tx = restored.begin(MAIN, None).unwrap();
    for (at, (_, formula)) in cells.into_iter().enumerate() {
        assert_eq!(tx.get(formula, RESULT).unwrap(), Some(int(at as i64 + 1)));
    }
}

#[test]
#[ignore = "release timing comparison"]
fn cold_derived_benchmark() {
    let timer = SystemClock::new();
    for _ in 0..3 {
        let disk = RamDisk::new();
        let (calls, loads) = (Calls::default(), Calls::default());
        let first = home(sheet((&calls, chase), None), &disk);
        let (cell, formula) = formulas(&first, 2_000)[0];
        let start = timer.monotonic();
        first.checkpoint().unwrap();
        let checkpoint = timer.monotonic().saturating_duration_since(start);
        let persisted = first.tree_persists().unwrap();
        drop(first);
        let pages = Arc::new(parts(&disk));
        let cold = reopen(&disk, &calls, &pages, &loads);
        calls.store(0, Ordering::SeqCst);
        let before = cold.tree_loads().unwrap();
        let start = timer.monotonic();
        edit(&cold, |tx| tx.put(formula, FLAG, int(1)));
        let unrelated = timer.monotonic().saturating_duration_since(start);
        let total = cold.tree_loads().unwrap() - before;
        let loaded = loads.load(Ordering::SeqCst);
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        let start = timer.monotonic();
        edit(&cold, |tx| tx.put(cell, VALUE, int(-5)));
        let watched = timer.monotonic().saturating_duration_since(start);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert_eq!(shown(&cold, formula, RESULT), -5);
        println!(
            "checkpoint {checkpoint:?} ({persisted} total nodes, {} parts nodes, {} parts pages), \
             unrelated {unrelated:?} ({total} tree loads, {loaded} parts pages), watched {watched:?}",
            pages.nodes, pages.slots.len()
        );
    }
}

#[test]
fn forks_and_disjoint_rebases_share_cold_parts_until_a_watched_write() {
    let disk = RamDisk::new();
    let (calls, loads) = (Calls::default(), Calls::default());
    let first = home(sheet((&calls, chase), None), &disk);
    let cells = formulas(&first, 2);
    first.checkpoint().unwrap();
    drop(first);
    let pages = Arc::new(parts(&disk));
    calls.store(0, Ordering::SeqCst);
    let cold = reopen(&disk, &calls, &pages, &loads);
    let fork = || {
        cold.fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
            .unwrap()
    };
    let (a, b) = (fork(), fork());
    let (cell, formula) = cells[0];
    let mut slow = cold.begin(a, None).unwrap();
    slow.put(formula, FLAG, int(5)).unwrap();
    cold.act(a, |tx| tx.put(cells[1].1, FLAG, int(8))).unwrap();
    assert!(cold.commit(slow).is_committed());
    cold.checkpoint().unwrap();
    assert_eq!(loads.load(Ordering::SeqCst), 0);
    drop(cold);
    let reopened = reopen(&disk, &calls, &pages, &loads);
    for (branch, value) in [(a, 12), (b, 19)] {
        reopened
            .act(branch, |tx| tx.put(cell, VALUE, int(value)))
            .unwrap();
    }
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    for (branch, value, flag) in [(a, 12, Some(int(5))), (b, 19, None), (MAIN, 1, None)] {
        let mut tx = reopened.begin(branch, None).unwrap();
        assert_eq!(tx.get(formula, RESULT).unwrap(), Some(int(value)));
        assert_eq!(tx.get(formula, FLAG).unwrap(), flag);
    }
}

#[test]
fn an_unread_aspect_can_become_a_dependency_before_the_writer_fence() {
    let disk = RamDisk::new();
    let calls = Calls::default();
    let open = || {
        home(
            sheet(
                (&calls, |reads, entity| {
                    if int_of(reads.get(entity, FLAG)?) == 0 {
                        return Ok(0);
                    }
                    Ok(int_of(reads.get(entity, TARGET)?))
                }),
                None,
            ),
            &disk,
        )
    };
    let first = open();
    let formula = first
        .act(MAIN, |tx| {
            reader(tx)?;
            on_sheet(tx, FORMULA, 1)
        })
        .unwrap()
        .0;
    first.checkpoint().unwrap();
    drop(first);
    let cold = open();
    let mut slow = cold.begin(MAIN, None).unwrap();
    slow.put(formula, TARGET, int(9)).unwrap();
    edit(&cold, |tx| tx.put(formula, FLAG, int(1)));
    assert!(matches!(
        cold.commit(slow),
        CommitOutcome::ProvenNoEffect(Error::Conflict(ConflictReason::ReadSetChanged))
    ));
    assert_eq!(shown(&cold, formula, RESULT), 0);
    cold.checkpoint().unwrap();
    drop(cold);
    // The incremental checkpoint must also pick up the new absent read.
    let cold = open();
    edit(&cold, |tx| tx.put(formula, TARGET, int(9)));
    assert_eq!(shown(&cold, formula, RESULT), 9);
}

#[test]
fn a_constant_producer_still_tracks_target_birth_death_and_output_overwrite() {
    let disk = RamDisk::new();
    let calls = Calls::default();
    let open = || home(sheet((&calls, |_, _| Ok(17)), None), &disk);
    let first = open();
    let old = first
        .act(MAIN, |tx| {
            reader(tx)?;
            on_sheet(tx, FORMULA, 1)
        })
        .unwrap()
        .0;
    first.checkpoint().unwrap();
    drop(first);
    let cold = open();
    let new = cold.act(MAIN, |tx| on_sheet(tx, FORMULA, 1)).unwrap().0;
    assert_eq!(shown(&cold, new, RESULT), 17);
    cold.checkpoint().unwrap();
    drop(cold);
    let cold = open();
    edit(&cold, |tx| tx.delete(old).map(drop));
    cold.checkpoint().unwrap();
    drop(cold);
    // A stale entry for the deleted target would fail declaration here.
    let cold = open();
    calls.store(0, Ordering::SeqCst);
    edit(&cold, |tx| tx.put(new, RESULT, int(-1)));
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert_eq!(shown(&cold, new, RESULT), 17);
    assert_eq!(shown(&cold, old, RESULT), 0);
}

#[test]
fn a_replayed_input_checkpointed_stays_settled_across_unrelated_edits() {
    let disk = RamDisk::new();
    let calls = Calls::default();
    let open = || home(sheet((&calls, chase), None), &disk);
    let first = open();
    let (cell, formula) = formulas(&first, 1)[0];
    first.checkpoint().unwrap();
    edit(&first, |tx| tx.put(cell, VALUE, int(33)));
    drop(first);
    calls.store(0, Ordering::SeqCst);
    let replayed = open();
    replayed.checkpoint().unwrap();
    drop(replayed);
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    let cold = open();
    edit(&cold, |tx| tx.put(formula, FLAG, int(1)));
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    assert_eq!(shown(&cold, formula, RESULT), 33);
    edit(&cold, |tx| tx.put(cell, VALUE, int(44)));
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert_eq!(shown(&cold, formula, RESULT), 44);
}
