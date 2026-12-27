//! An environment fork copies its parent in a bounded number of writes and
//! flushes, however many pages and blobs it carries: pages go out in
//! contiguous runs, the blobs in one batch, and one flush of each makes them
//! durable before the manifest names them. A fork the power cuts before its
//! manifest publishes reopens as no copy at all or is refused as incomplete,
//! never as part of one, and one cut after reopens whole; a torn page of a
//! published fork is refused, never read; and a reopened fork reads every
//! row, blob and effect its parent had, under its own inert posture.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use worth_authz::{Ability, DisclosedField};
use worth_home::{Home, HomeConfig};
use worth_id::{EntityId, HomeId};
use worth_relational::{EffectIntent, EffectPayload, EffectPosture, MAIN};
use worth_store::{
    AchievedDurability, BlobId, Media, MediaCounterObserver, RamDisk, RamMedia, SharedCachePool,
    StorageBudgetEnvelope, SyncStrength, WriterLease,
};
use worth_value::{BlobRef, Value};

use super::fixture::{admit, clock, label, open, principal, schema, SCOPE};

/// A label of most of a page, so every row is a page of its own.
const LABEL_BYTES: usize = 3 << 10;
/// A blob of two chunks.
const BLOB_BYTES: usize = 100 << 10;
const FORK: HomeId = HomeId::from_bytes([8; 16]);

/// A checkpointed parent: its labelled nodes, its effects' blobs and the
/// reader who may see them.
struct Parent {
    home: Home,
    nodes: Vec<(EntityId, String)>,
    blobs: Vec<(BlobId, Vec<u8>)>,
    reader: EntityId,
}

fn parent(rows: usize, blobs: u8) -> Parent {
    let home = open(&RamDisk::new(), schema(), &clock());
    let reader = principal(1);
    admit(&home, reader, SCOPE, &[Ability::Read]);
    let names: Vec<String> = (0..rows)
        .map(|at| format!("{at:05}{}", "n".repeat(LABEL_BYTES)))
        .collect();
    let nodes = home
        .act(MAIN, |tx| {
            Ok((names.iter().zip(1..))
                .map(|(name, rank)| (label(tx, name, rank), name.clone()))
                .collect::<Vec<_>>())
        })
        .unwrap()
        .0;
    let blobs: Vec<(BlobId, Vec<u8>)> = (0..blobs)
        .map(|at| {
            let bytes = vec![at; BLOB_BYTES];
            (home.blobs().put(&bytes).unwrap(), bytes)
        })
        .collect();
    home.act(MAIN, |tx| {
        for ((blob, bytes), operation) in blobs.iter().zip(1..) {
            let id = blob.to_bytes();
            let length = u64::try_from(bytes.len()).unwrap();
            tx.enqueue_effect(EffectIntent {
                destination: 3,
                operation,
                payload: EffectPayload::Blob(BlobRef::new(id, id, length)),
                max_sends: None,
            });
        }
        Ok(())
    })
    .unwrap();
    home.checkpoint().unwrap();
    Parent {
        home,
        nodes,
        blobs,
        reader,
    }
}

/// The fork's config: a dirty envelope of 256 KiB, so its page copy writes
/// back many times before the checkpoint that publishes it.
fn fork_config() -> HomeConfig {
    let envelope = StorageBudgetEnvelope::new(2 << 20, 512 << 10, 256 << 10, 256 << 10).unwrap();
    HomeConfig::new(FORK, clock()).cache_pool(SharedCachePool::new(envelope))
}

/// What a home holds of `parent`.
#[derive(Debug, PartialEq)]
enum Holds {
    Whole,
    Nothing,
}

/// Every row, blob and effect of `parent`, or none of them: anything
/// between, or a byte that differs, fails the test.
fn copy_of(home: &Home, parent: &Parent) -> Holds {
    let effects = home.effects().unwrap();
    let view = home.view(MAIN, parent.reader, None);
    let visible = view.as_ref().ok().and_then(|view| {
        let row = view.get(parent.nodes.first()?.0, super::fixture::LABEL);
        row.unwrap().map(drop)
    });
    if effects.is_empty() && visible.is_none() {
        return Holds::Nothing;
    }
    let view = view.unwrap();
    for (node, name) in &parent.nodes {
        let row = view.get(*node, super::fixture::LABEL).unwrap().unwrap();
        let field = row.field(0).and_then(DisclosedField::value);
        assert_eq!(field, Some(&Value::text(name.as_str())), "row {node:?}");
    }
    for (blob, bytes) in &parent.blobs {
        assert_eq!(&home.blobs().read_all(*blob).unwrap(), bytes);
    }
    let inherited = parent.home.effects().unwrap();
    assert_eq!(effects.len(), inherited.len());
    for (copied, original) in effects.iter().zip(&inherited) {
        assert_eq!(copied.id(), original.id());
        assert_eq!(copied.intent(), original.intent());
    }
    assert_eq!(home.effect_posture().unwrap(), EffectPosture::Inert);
    Holds::Whole
}

#[test]
fn a_fork_writes_its_pages_in_runs_and_flushes_a_bounded_number_of_times() {
    let parent = parent(600, 24);
    let disk = RamDisk::new();
    let fork = parent
        .home
        .environment_fork(Arc::new(RamMedia::new(&disk)), fork_config())
        .unwrap()
        .0;
    let copied = fork.media_counters();
    assert_eq!(copy_of(&fork, &parent), Holds::Whole);
    // One write per page and one flush per blob or write-back would be
    // over 600 writes and 30 flushes.
    assert!(copied.writes <= 64, "{copied:?}");
    assert!(copied.syncs() <= 10, "{copied:?}");
    drop(fork);
    let reopened = Home::open(RamMedia::new(&disk), schema(), fork_config())
        .unwrap()
        .0;
    assert_eq!(copy_of(&reopened, &parent), Holds::Whole);
}

/// A torn write: its file, the offset it began at and the bytes that landed.
type Torn = (String, u64, Vec<u8>);

/// A [`RamMedia`] whose power fails at its `cut`-th mutation, a write or
/// append of which lands half its bytes on the platter first, with every
/// earlier byte of its file and the file's name; from then on it refuses
/// everything, as the process that held it is gone.
struct PowerCut {
    inner: RamMedia,
    disk: RamDisk,
    cut: usize,
    seen: AtomicUsize,
    dead: AtomicBool,
    torn: Mutex<Option<Torn>>,
}

impl PowerCut {
    fn new(disk: &RamDisk, cut: usize) -> Arc<Self> {
        Arc::new(Self {
            inner: RamMedia::new(disk),
            disk: disk.clone(),
            cut,
            seen: AtomicUsize::new(0),
            dead: AtomicBool::new(false),
            torn: Mutex::new(None),
        })
    }

    fn alive(&self) -> Result<(), worth_store::Error> {
        match self.dead.load(Ordering::SeqCst) {
            true => Err(worth_store::Error::Crashed),
            false => Ok(()),
        }
    }

    /// Counts one mutation; at the cut the power fails once the write
    /// `torn` names lands and its file and the file's name reach the platter.
    fn mutation(&self, torn: impl FnOnce() -> Option<Torn>) -> Result<(), worth_store::Error> {
        self.alive()?;
        if self.seen.fetch_add(1, Ordering::SeqCst) == self.cut {
            if let Some((name, offset, bytes)) = torn() {
                drop(self.inner.write_at(&name, offset, &bytes));
                drop(self.inner.sync(&name, SyncStrength::Full));
                let parent = name.rsplit_once('/').map_or("", |(dir, _)| dir);
                drop(self.inner.sync_namespace(parent));
                *self.torn.lock().unwrap() = Some((name, offset, bytes));
            }
            self.dead.store(true, Ordering::SeqCst);
            self.disk.crash();
            return Err(worth_store::Error::Crashed);
        }
        Ok(())
    }
}

fn half(bytes: &[u8]) -> &[u8] {
    bytes.get(..bytes.len() / 2).unwrap_or_default()
}

impl Media for PowerCut {
    fn lock(&self) -> Result<WriterLease, worth_store::Error> {
        self.alive()?;
        self.inner.lock()
    }

    fn exclude_readers(
        &self,
        name: &str,
    ) -> Result<Option<worth_store::ReaderExclusion>, worth_store::Error> {
        self.inner.exclude_readers(name)
    }

    fn read_range(
        &self,
        name: &str,
        offset: u64,
        len: usize,
    ) -> Result<Vec<u8>, worth_store::Error> {
        self.alive()?;
        self.inner.read_range(name, offset, len)
    }

    fn write_at(&self, name: &str, offset: u64, bytes: &[u8]) -> Result<(), worth_store::Error> {
        self.mutation(|| Some((name.to_owned(), offset, half(bytes).to_vec())))?;
        self.inner.write_at(name, offset, bytes)
    }

    fn append(&self, name: &str, bytes: &[u8]) -> Result<u64, worth_store::Error> {
        self.mutation(|| {
            let end = self.inner.stat(name).ok().flatten().unwrap_or(0);
            Some((name.to_owned(), end, half(bytes).to_vec()))
        })?;
        self.inner.append(name, bytes)
    }

    fn sync(
        &self,
        name: &str,
        strength: SyncStrength,
    ) -> Result<AchievedDurability, worth_store::Error> {
        self.mutation(|| None)?;
        self.inner.sync(name, strength)
    }

    fn sync_namespace(&self, dir: &str) -> Result<(), worth_store::Error> {
        self.mutation(|| None)?;
        self.inner.sync_namespace(dir)
    }

    fn atomic_replace(&self, name: &str, bytes: &[u8]) -> Result<(), worth_store::Error> {
        self.mutation(|| None)?;
        self.inner.atomic_replace(name, bytes)
    }

    fn truncate(&self, name: &str, len: u64) -> Result<(), worth_store::Error> {
        self.mutation(|| None)?;
        self.inner.truncate(name, len)
    }

    fn remove(&self, name: &str) -> Result<(), worth_store::Error> {
        self.mutation(|| None)?;
        self.inner.remove(name)
    }

    fn list(&self, dir: &str) -> Result<Vec<String>, worth_store::Error> {
        self.alive()?;
        self.inner.list(dir)
    }

    fn stat(&self, name: &str) -> Result<Option<u64>, worth_store::Error> {
        self.alive()?;
        self.inner.stat(name)
    }

    fn observer(&self) -> MediaCounterObserver {
        self.inner.observer()
    }
}

#[test]
fn a_fork_the_power_cuts_at_any_step_reopens_as_no_copy_or_is_refused() {
    let parent = parent(48, 3);
    let whole = PowerCut::new(&RamDisk::new(), usize::MAX);
    drop(
        parent
            .home
            .environment_fork(whole.clone(), fork_config())
            .unwrap(),
    );
    let steps = whole.seen.load(Ordering::SeqCst);
    let (mut refused, mut tears) = (0, 0);
    for cut in 0..steps {
        let disk = RamDisk::new();
        let media = PowerCut::new(&disk, cut);
        let forked = parent.home.environment_fork(media.clone(), fork_config());
        assert!(forked.is_err(), "step {cut} of {steps} was cut");
        // The torn half is on the platter, under its name, as the reopen sees it.
        if let Some((name, offset, bytes)) = media.torn.lock().unwrap().take() {
            let start = usize::try_from(offset).unwrap();
            let landed = disk
                .contents(&name)
                .unwrap_or_else(|| panic!("{name} lost"));
            let prefix = landed.get(start..start + bytes.len());
            assert_eq!(prefix, Some(bytes.as_slice()), "step {cut} tore {name}");
            tears += 1;
        }
        match Home::open(RamMedia::new(&disk), schema(), fork_config()) {
            Err(error) => {
                let refusal = error.to_string();
                assert!(refusal.contains("incomplete child checkpoint"), "{refusal}");
                refused += 1;
            }
            Ok((home, _)) => assert_eq!(copy_of(&home, &parent), Holds::Nothing, "step {cut}"),
        }
    }
    // Only a cut at the empty first index or the first manifest leaves a
    // fresh home; the manifest that publishes the copy is the fork's last
    // mutation.
    assert_eq!(refused, steps - 2);
    assert!(tears > 0, "no cut tore a write");
}

#[test]
fn a_fork_the_power_cuts_once_it_returns_reopens_as_the_whole_copy() {
    let parent = parent(600, 4);
    let disk = RamDisk::new();
    let fork = parent
        .home
        .environment_fork(Arc::new(RamMedia::new(&disk)), fork_config())
        .unwrap()
        .0;
    drop(fork);
    // Every page the deferred flush covers is durable before the manifest.
    disk.crash();
    let reopened = Home::open(RamMedia::new(&disk), schema(), fork_config())
        .unwrap()
        .0;
    assert_eq!(copy_of(&reopened, &parent), Holds::Whole);
}

#[test]
fn a_torn_page_of_a_published_fork_is_refused_never_read() {
    let parent = parent(48, 0);
    let disk = RamDisk::new();
    let fork = parent
        .home
        .environment_fork(Arc::new(RamMedia::new(&disk)), fork_config())
        .unwrap()
        .0;
    drop(fork);
    let slots = disk.contents("pages/slots.dat").unwrap();
    // Every page's second half is lost, as a write torn at each sector would.
    let mut refused = 0;
    for slot in 0..slots.len() / 4096 {
        let torn = vec![0; 2048];
        assert!(disk.corrupt("pages/slots.dat", slot * 4096 + 2048, &torn));
    }
    match Home::open(RamMedia::new(&disk), schema(), fork_config()) {
        Err(error) => assert!(error.to_string().contains("corrupt"), "{error}"),
        Ok((home, _)) => {
            let view = home.view(MAIN, parent.reader, None);
            for (node, name) in &parent.nodes {
                let read = view
                    .as_ref()
                    .map_err(Clone::clone)
                    .and_then(|view| view.get(*node, super::fixture::LABEL));
                match read {
                    Ok(row) => {
                        let row = row.unwrap();
                        let field = row.field(0).and_then(DisclosedField::value);
                        assert_eq!(field, Some(&Value::text(name.as_str())));
                    }
                    Err(_) => refused += 1,
                }
            }
            assert!(refused > 0);
        }
    }
}
