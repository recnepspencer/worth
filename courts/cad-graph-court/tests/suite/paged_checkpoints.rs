//! Paged checkpoints on real `FsMedia`: a checkpoint flushes every tree to
//! store pages and keeps only their handles, so reopening reads a constant
//! amount whatever the data or checkpoint history, retained undo history
//! is served from evictable pages under a tight cache envelope, and a
//! damaged page surfaces as the store's typed integrity error. The Lean
//! model `PagedTreeStoreRefinement` proves the flush and cold-read laws;
//! its conformance vector is replayed here against real paged trees.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicUsize;
use std::sync::Arc;

use cad_graph_court::slots::{flip_slot, slot_count};
use cad_graph_court::{body, clock, config, reader, schema, Body, FACE, READER, TAG};
use worth_home::{Home, OpenReport};
use worth_id::EntityId;
use worth_ptree::{Count, Edit, PTree};
use worth_relational::{Error, PagedTreeStore, MAIN};
use worth_store::{
    Error as StoreError, FsMedia, MediaCounterSnapshot, RamDisk, RamMedia, SharedCachePool,
    StorageBudgetEnvelope, Store, StoreConfig,
};
use worth_value::Value;

fn directory(name: &str) -> PathBuf {
    let directory = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("paged-checkpoints")
        .join(name);
    let _ = fs::remove_dir_all(&directory);
    fs::create_dir_all(&directory).unwrap();
    directory
}

fn open_with(directory: &Path, pool: Option<SharedCachePool>) -> Result<(Home, OpenReport), Error> {
    let config = config(&clock());
    let config = match pool {
        Some(pool) => config.storage(worth_query_open::StoragePolicy {
            cache: worth_query_open::StorageCache::Shared(pool),
            ..Default::default()
        }),
        None => config,
    };
    Home::open(
        FsMedia::open(directory).unwrap(),
        schema(Arc::new(AtomicUsize::new(0))),
        config,
    )
}

/// A home holding `bodies` ring bodies of 40 vertices, checkpointed.
fn checkpointed(directory: &Path, bodies: u64) -> Vec<Body> {
    let (home, _) = open_with(directory, None).unwrap();
    home.act(MAIN, reader).unwrap();
    let built = (0..bodies)
        .map(|cluster| home.act(MAIN, |tx| body(tx, cluster, 40)).unwrap().0)
        .collect();
    home.checkpoint().unwrap();
    built
}

/// Reopens `directory` and answers what the open read from media.
fn reopen_reads(directory: &Path) -> (Home, OpenReport, MediaCounterSnapshot) {
    let (home, report) = open_with(directory, None).unwrap();
    let reads = home.media_counters();
    (home, report, reads)
}

fn tag_of(home: &Home, face: EntityId) -> Result<Option<i64>, Error> {
    let row = home.view(MAIN, READER, None)?.get(face, TAG)?;
    Ok(row.and_then(|row| match row.fields()[0].value() {
        Some(Value::Int(tag)) => Some(*tag),
        _ => None,
    }))
}

#[test]
fn a_cold_reopen_reads_the_same_whatever_the_data_or_checkpoint_history() {
    let small = directory("one-x");
    let large = directory("ten-x");
    let history = directory("hundred-checkpoints");
    checkpointed(&small, 4);
    checkpointed(&large, 40);
    let faces = checkpointed(&history, 4)[0].faces.clone();
    {
        let (home, _) = open_with(&history, None).unwrap();
        for round in 0..100 {
            home.act(MAIN, |tx| tx.put(faces[0], TAG, vec![Value::Int(round)]))
                .unwrap();
            home.checkpoint().unwrap();
        }
    }

    let (_, small_report, small_reads) = reopen_reads(&small);
    let (large_home, large_report, large_reads) = reopen_reads(&large);
    let (history_home, history_report, history_reads) = reopen_reads(&history);

    for report in [small_report, large_report, history_report] {
        assert!(report.from_checkpoint);
        assert_eq!(report.checkpoint_loads, 0, "opening loads no tree node");
        assert_eq!(report.replayed, 0, "a checkpoint leaves nothing to replay");
    }
    assert_eq!(
        large_reads.reads, small_reads.reads,
        "ten times the data reads the same at open: {small_reads:?} vs {large_reads:?}"
    );
    assert_eq!(
        history_reads.reads, small_reads.reads,
        "a hundred checkpoints read the same at open: {small_reads:?} vs {history_reads:?}"
    );
    assert_eq!(large_home.tree_loads().unwrap(), 0);
    assert_eq!(tag_of(&history_home, faces[0]).unwrap(), Some(99));
    assert!(
        history_home.tree_loads().unwrap() > 0,
        "the reopened root is cold: reading it loads pages"
    );
}

#[test]
fn a_hundred_undone_commits_are_served_from_evictable_pages_under_a_tight_envelope() {
    let directory = directory("undo-under-envelope");
    let faces = checkpointed(&directory, 8)[3].faces.clone();
    let envelope = StorageBudgetEnvelope::new(128 << 10, 0, 64 << 10, 4 << 20).unwrap();
    let pool = SharedCachePool::new(envelope);
    let (home, _) = open_with(&directory, Some(pool.clone())).unwrap();
    let original = tag_of(&home, faces[0]).unwrap();

    for round in 0..100 {
        home.act(MAIN, |tx| {
            tx.put(
                faces[round % faces.len()],
                TAG,
                vec![Value::Int(1_000 + round as i64)],
            )
        })
        .unwrap();
    }
    home.checkpoint().unwrap();
    let flushed = home.tree_loads().unwrap();
    for _ in 0..100 {
        home.undo(&home.branch_head(MAIN).unwrap(), None).unwrap();
    }
    assert_eq!(tag_of(&home, faces[0]).unwrap(), original);
    home.checkpoint().unwrap();
    for _ in 0..100 {
        home.branch_head(MAIN)
            .and_then(|head| home.redo(&head, &head, None))
            .unwrap();
    }
    assert_eq!(tag_of(&home, faces[0]).unwrap(), Some(1_080));

    let stats = pool.stats();
    assert!(
        home.tree_loads().unwrap() > flushed,
        "undo and redo read history back from pages"
    );
    assert_eq!(stats.pinned_bytes, 0, "no frame stays pinned: {stats:?}");
    assert!(
        stats.resident_bytes <= envelope.cache_bytes(),
        "residency stays inside the envelope: {stats:?}"
    );
    assert!(
        stats.evictions > 0,
        "history did not fit and was evicted: {stats:?}"
    );
}

/// Flips one payload byte of every page slot except `keep`.
fn damage_slots(directory: &Path, keep: Option<u64>) {
    for slot in (0..slot_count(directory)).filter(|slot| Some(*slot) != keep) {
        flip_slot(directory, slot);
    }
}

/// The slot written last: the checkpoint's manifest page, since a fresh
/// store allocates slots in order and the file ends inside the last one.
fn last_slot(directory: &Path) -> u64 {
    slot_count(directory) - 1
}

fn is_corrupt(error: &Error) -> bool {
    matches!(error, Error::Store(StoreError::Corrupt { .. }))
}

#[test]
fn a_damaged_manifest_page_refuses_the_open_with_a_typed_integrity_error() {
    let directory = directory("damaged-manifest");
    checkpointed(&directory, 2);
    damage_slots(&directory, None);
    let refused = open_with(&directory, None).err().expect("the open refuses");
    assert!(is_corrupt(&refused), "{refused:?}");
}

#[test]
fn a_damaged_tree_page_refuses_the_read_that_reaches_it_with_a_typed_integrity_error() {
    let directory = directory("damaged-tree");
    let faces = checkpointed(&directory, 2)[1].faces.clone();
    damage_slots(&directory, Some(last_slot(&directory)));
    let (home, report) = open_with(&directory, None).expect("the manifest page is intact");
    assert_eq!(report.checkpoint_loads, 0);
    let refused = tag_of(&home, faces[0]).expect_err("the read refuses");
    assert!(is_corrupt(&refused), "{refused:?}");
    let scan = home
        .view(MAIN, READER, None)
        .and_then(|view| view.scan_fields(FACE, None, &[TAG], None))
        .expect_err("a scan refuses too");
    assert!(is_corrupt(&scan), "{scan:?}");
}

const REFINEMENT: &str = include_str!(
    "../../../../proofs/lean/composition/paged_tree_store/PagedTreeStoreRefinement.lean"
);

/// The numbers of the array the Lean file defines as `name`.
fn lean_vector(lean: &str, name: &str) -> Vec<u64> {
    let start = lean
        .find(&format!("def {name} "))
        .expect("the Lean file defines the vector");
    let open = start + lean[start..].find('[').expect("a list") + 1;
    let close = open + lean[open..].find(']').expect("a closed list");
    lean[open..close]
        .split(',')
        .map(|n| n.trim().parse().expect("a decimal number"))
        .collect()
}

type Paged = PagedTreeStore<u64, u64, Count>;

fn distance(a: u64, b: u64) -> u64 {
    a.abs_diff(b)
}

/// The model's five measurements, taken of a real paged tree of `entries`
/// keys: pages a second flush persists, length drift (and loads) across a
/// cold reopen, each key's load count against the height, keys whose cold
/// read differs, and pages a full cold scan loads against pages persisted.
fn measured(entries: u64) -> Vec<u64> {
    let (store, _) = Store::open(
        RamMedia::new(&RamDisk::new()),
        StoreConfig::new(cad_graph_court::HOME),
    )
    .unwrap();
    let writer = Paged::new(store.pages().clone());
    let built = PTree::new(writer.clone())
        .edit_batch((0..entries).map(|key| Edit::Put(key, key * 10)))
        .unwrap();
    let height = built.height().unwrap() as u64;
    let flushed = built.flush().unwrap();
    let persisted = writer.persists();
    flushed.flush().unwrap();
    let again = writer.persists() - persisted;

    let reader = Paged::new(store.pages().clone());
    let root = *flushed.root_handle().expect("a flushed root is cold");
    let cold = PTree::from_cold_root(reader.clone(), root, flushed.len(), flushed.summary());
    let drift = distance(cold.len() as u64, entries) + reader.loads();
    let mut load_drift = 0;
    let mut differ = 0;
    for key in [
        0,
        1,
        entries / 2,
        entries.saturating_sub(1),
        entries,
        entries + 7,
    ] {
        let before = reader.loads();
        let value = cold.get(&key).unwrap().map(|value| *value);
        load_drift += distance(reader.loads() - before, height);
        differ += u64::from(value != built.get(&key).unwrap().map(|value| *value));
    }
    let before = reader.loads();
    assert_eq!(cold.iter().count(), entries as usize);
    let scan = distance(reader.loads() - before, persisted);
    vec![again, drift, load_drift, differ, scan]
}

#[test]
fn real_paged_trees_measure_as_the_refinement_model_does() {
    let vector = lean_vector(REFINEMENT, "refinementVector");
    for entries in [1, 40, 3_000] {
        assert_eq!(
            measured(entries),
            vector,
            "a paged tree of {entries} entries"
        );
    }
}

#[test]
fn frames_and_decoded_nodes_share_a_tight_envelope_and_warm_reads_load_from_them() {
    let envelope = StorageBudgetEnvelope::new(128 << 10, 0, 64 << 10, 4 << 20).unwrap();
    let (store, _) = Store::open(
        RamMedia::new(&RamDisk::new()),
        StoreConfig::new(cad_graph_court::HOME).with_envelope(envelope),
    )
    .unwrap();
    let writer = Paged::new(store.pages().clone());
    let flushed = PTree::new(writer)
        .edit_batch((0..20_000u64).map(|key| Edit::Put(key, key * 10)))
        .unwrap()
        .flush()
        .unwrap();
    let reader = Paged::new(store.pages().clone());
    let root = *flushed.root_handle().expect("a flushed root is cold");
    let cold = PTree::from_cold_root(reader.clone(), root, flushed.len(), flushed.summary());
    let mut most = 0;
    for key in (0..20_000u64).step_by(7) {
        assert_eq!(cold.get(&key).unwrap().map(|value| *value), Some(key * 10));
        let held = store.pages().cache_pool().stats();
        assert!(held.resident_bytes + held.decoded_bytes <= envelope.cache_bytes());
        most = most.max(held.decoded_bytes);
    }
    assert!(most > 0, "no decoded node was kept");
}
