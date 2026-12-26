//! Readers pinned to old versions of a store in a real directory, and a
//! read-only snapshot of it, while checkpoints retire and reuse page slots,
//! recorded for `PinnedPageReuse.qnt`.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use worth_store::{
    CheckpointReceipt, Error, FsMedia, Media, MediaOp, PageRef, PagedNodeStore, RamDisk, RamMedia,
    RootPin, SharedCachePool, SnapshotDirectory, StorageBudgetEnvelope, Store,
};

use crate::suite::quint_traces::{int, itf, same_as_committed};
use crate::{config, scratch_dir, Landing, ScriptedMedia};

const TRACE: &str =
    include_str!("../../../../../proofs/quint/conformance/pinned_page_reuse.itf.json");

/// How long a step waits for the other thread before the test fails.
const BUDGET: Duration = Duration::from_secs(20);

/// A page's bytes: its model value, then padding that repeats it.
fn page(value: u64) -> Vec<u8> {
    value.to_le_bytes().repeat(40)
}

/// The value `page` reads, 0 for a page that is refused.
fn value(read: Result<Arc<[u8]>, Error>) -> u64 {
    let Ok(bytes) = read else { return 0 };
    let value = u64::from_le_bytes(bytes[..8].try_into().unwrap());
    assert_eq!(&*bytes, page(value), "a read returns one whole page");
    value
}

/// A point on the media where the next operation of one kind stops until
/// the script lets it go on.
struct Gate {
    armed: AtomicBool,
    reached: Sender<()>,
    release: Mutex<Receiver<bool>>,
}

/// The script's side of a [`Gate`].
struct Held {
    gate: Arc<Gate>,
    reached: Receiver<()>,
    release: Sender<bool>,
}

impl Held {
    fn new() -> Self {
        let (reached, arrivals) = channel();
        let (release, decisions) = channel();
        let gate = Arc::new(Gate {
            armed: AtomicBool::new(false),
            reached,
            release: Mutex::new(decisions),
        });
        Self {
            gate,
            reached: arrivals,
            release,
        }
    }

    /// Runs `work` on its own thread until it stops at the gate.
    fn stopped<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> T + Send + 'static,
    ) -> JoinHandle<T> {
        self.gate.armed.store(true, Ordering::SeqCst);
        let running = std::thread::spawn(work);
        self.reached
            .recv_timeout(BUDGET)
            .expect("the operation reaches the media");
        running
    }
}

impl Gate {
    fn pass(&self) -> Result<(), Error> {
        if !self.armed.swap(false, Ordering::SeqCst) {
            return Ok(());
        }
        self.reached.send(()).unwrap();
        match self.release.lock().unwrap().recv_timeout(BUDGET) {
            Ok(true) => Ok(()),
            _ => Err(Error::Crashed),
        }
    }
}

/// One reader: the version it opened, and its pin until it drops it.
struct Reader {
    root: PageRef,
    leaf: PageRef,
    pin: Option<RootPin>,
}

/// A store, the version its next checkpoint names, and what is in flight.
struct Pages {
    dir: PathBuf,
    pool: SharedCachePool,
    publication: Held,
    cold: Held,
    /// Taken only while a crash replaces it.
    store: Option<Arc<Store>>,
    head: Option<PageRef>,
    written: u64,
    readers: [Option<Reader>; 2],
    /// Every live reference the script can name by its slot.
    newest: Vec<PageRef>,
    /// Generation of the last durably published page index.
    published_index: Option<u64>,
    checkpoint: Option<JoinHandle<Result<CheckpointReceipt, Error>>>,
    read: Option<JoinHandle<u64>>,
    /// A snapshot and the version it opened, unread until it leaves.
    snapshot: Option<(Store, PageRef)>,
}

impl Pages {
    fn new() -> Self {
        let dir = scratch_dir("pinned-page-trace");
        let envelope = StorageBudgetEnvelope::new(64 << 10, 0, 32 << 10, 64 << 10).unwrap();
        let pool = SharedCachePool::new(envelope);
        let (publication, cold) = (Held::new(), Held::new());
        let (store, _) = opened(&dir, &pool, &publication, &cold);
        Self {
            dir,
            pool,
            publication,
            cold,
            store: Some(store),
            head: None,
            written: 0,
            readers: [None, None],
            newest: Vec::new(),
            published_index: None,
            checkpoint: None,
            read: None,
            snapshot: None,
        }
    }

    fn store(&self) -> &Arc<Store> {
        self.store.as_ref().unwrap()
    }

    fn pages(&self) -> &PagedNodeStore {
        self.store().pages()
    }

    /// The last page written in `slot`.
    fn at(&self, slot: u64) -> PageRef {
        let mut found = self.newest.iter().rev();
        *found.find(|page| page.slot() == slot).unwrap()
    }

    fn write(&mut self, children: &[PageRef]) -> PageRef {
        let bytes = page(self.written + 1);
        let written = self.pages().write(&bytes, children).unwrap();
        self.written += 1;
        self.newest.push(written);
        written
    }

    fn step(&mut self, op: &str, slot: Option<u64>, reader: usize) {
        match op {
            "write" => {
                let leaf = match slot {
                    Some(slot) => self.at(slot),
                    None => self.write(&[]),
                };
                self.head = Some(self.write(&[leaf]));
            }
            "refuse write" => {
                let leaf = self.at(slot.unwrap());
                let refused = self.pages().write(&page(0), &[leaf]);
                assert!(matches!(refused, Err(Error::PageMissing { .. })));
            }
            "pin" => {
                let root = self.at(slot.unwrap());
                let pin = self.pages().pin_root(root).unwrap();
                let leaf = self.pages().children(root).unwrap()[0];
                self.readers[reader - 1] = Some(Reader {
                    root,
                    leaf,
                    pin: Some(pin),
                });
            }
            "refuse pin" => {
                let refused = self.pages().pin_root(self.at(slot.unwrap())).err();
                assert!(matches!(refused, Some(Error::PageMissing { .. })));
            }
            "drop" => self.readers[reader - 1].as_mut().unwrap().pin = None,
            "plan" => {
                let (store, root) = (Arc::clone(self.store()), self.head.unwrap());
                self.checkpoint = Some(
                    self.publication
                        .stopped(move || store.reclaim_pages(&[root], store.last_lsn())),
                );
            }
            "publish" => {
                self.publication.release.send(true).unwrap();
                let published = self.checkpoint.take().unwrap().join().unwrap().unwrap();
                self.published_index = Some(published.generation);
            }
            "load" => {
                self.empty_the_cache();
                let (store, root) = (Arc::clone(self.store()), self.at(slot.unwrap()));
                self.read = Some(self.cold.stopped(move || value(store.pages().read(root))));
            }
            "land" => self.cold.release.send(true).unwrap(),
            "crash" => self.crash(),
            "snapshot" => {
                let directory = SnapshotDirectory::open(&self.dir).unwrap();
                let opened = Store::open_snapshot(directory, config(9), |_, roots, _| {
                    Ok::<_, Error>(roots[0])
                });
                self.snapshot = Some(opened.unwrap());
            }
            // `observe` reads it.
            "leave" => {}
            other => panic!("unscripted {other}"),
        }
    }

    /// Another home's pages push every clean frame out of the shared cache.
    fn empty_the_cache(&self) {
        let other = config(8).with_cache_pool(self.pool.clone());
        let (other, _) = Store::open(RamMedia::new(&RamDisk::new()), other).unwrap();
        for _ in 0..200 {
            other.pages().write(&[0; 3500], &[]).unwrap();
        }
        other.checkpoint(&[], other.last_lsn()).unwrap();
    }

    /// The writer dies, with a planned checkpoint failing at its manifest.
    /// A snapshot stays: it stands for another process.
    fn crash(&mut self) {
        if let Some(planned) = self.checkpoint.take() {
            self.publication.release.send(false).unwrap();
            assert!(planned.join().unwrap().is_err());
        }
        self.readers = [None, None];
        let last = Arc::into_inner(self.store.take().unwrap());
        drop(last.expect("nothing else keeps the writer's lease"));
        let (store, roots) = opened(&self.dir, &self.pool, &self.publication, &self.cold);
        self.store = Some(store);
        self.head = roots.first().copied();
    }

    /// The root and leaf values of the version under `root`.
    fn version(&self, root: PageRef, leaf: PageRef) -> [u64; 2] {
        [root, leaf].map(|page| value(self.pages().read(page)))
    }

    /// Logical `slot_count` and persisted `min_new_generation` from the
    /// currently published `WRSTPIX3` index on disk.
    fn durable_index_meta(&self) -> (u64, u64) {
        let Some(gen_id) = self.published_index else {
            return (0, 1);
        };
        let media = FsMedia::open(&self.dir).unwrap();
        let name = format!("pages/index-{gen_id:016x}");
        let header = media.read_range(&name, 0, 24).unwrap();
        assert_eq!(&header[..8], b"WRSTPIX3");
        let slots = u64::from_le_bytes(header[8..16].try_into().unwrap());
        let min_new_gen = u64::from_le_bytes(header[16..24].try_into().unwrap());
        (slots, min_new_gen)
    }

    fn observe(
        &mut self,
        op: &str,
        slot: Option<u64>,
        reader: usize,
    ) -> Vec<(&'static str, String)> {
        let arrived = if op == "land" {
            self.read.take().unwrap().join().unwrap()
        } else {
            0
        };
        let left = self.snapshot.take_if(|_| op == "leave");
        let left = left.map_or([0; 2], |(store, root)| {
            let leaf = store.pages().children(root).unwrap()[0];
            [root, leaf].map(|page| value(store.pages().read(page)))
        });
        let (index_slots, min_new_gen) = self.durable_index_meta();
        let head = self.head.map_or([0; 2], |root| {
            let leaf = self.pages().children(root).unwrap()[0];
            self.version(root, leaf)
        });
        let seen = [0, 1].map(|reader| {
            let reader: Option<&Reader> = self.readers[reader].as_ref();
            reader.map_or([0; 2], |reader| match &reader.pin {
                Some(pin) => [reader.root, reader.leaf].map(|page| value(pin.read(page))),
                None => self.version(reader.root, reader.leaf),
            })
        });
        vec![
            ("op", format!("\"{op}\"")),
            (
                "slot",
                slot.map_or_else(|| "{ \"#bigint\": \"-1\" }".into(), int),
            ),
            ("reader", int(reader as u64)),
            ("headSlot", int(self.head.map_or(0, |root| root.slot()))),
            (
                "headGen",
                int(self.head.map_or(0, |root| root.generation())),
            ),
            ("indexSlots", int(index_slots)),
            ("minNewGen", int(min_new_gen)),
            ("root", int(head[0])),
            ("leaf", int(head[1])),
            ("root1", int(seen[0][0])),
            ("leaf1", int(seen[0][1])),
            ("root2", int(seen[1][0])),
            ("leaf2", int(seen[1][1])),
            ("arrived", int(arrived)),
            ("snapshotRoot", int(left[0])),
            ("snapshotLeaf", int(left[1])),
        ]
    }
}

/// Opens `dir` behind the two gates, with the roots its manifest names.
fn opened(
    dir: &Path,
    pool: &SharedCachePool,
    publication: &Held,
    cold: &Held,
) -> (Arc<Store>, Vec<PageRef>) {
    let (manifest, slots) = (Arc::clone(&publication.gate), Arc::clone(&cold.gate));
    let media =
        ScriptedMedia::new(FsMedia::open(dir).unwrap()).with_hook(move |op, name, landing| {
            match (op, landing) {
                (MediaOp::AtomicReplace, Landing::Before) if name == "manifest" => manifest.pass(),
                // The bytes have left the media and the read has not returned.
                (MediaOp::Read, Landing::After) if name == "pages/slots.dat" => slots.pass(),
                _ => Ok(()),
            }
        });
    let (store, recovery) =
        Store::open(media, config(9).with_cache_pool(pool.clone())).expect("the store opens");
    (Arc::new(store), recovery.roots().to_vec())
}

#[test]
fn pinned_readers_and_a_snapshot_outlive_slot_reuse_in_the_recorded_page_trace() {
    let mut run = Pages::new();
    // Each step is `op`, `op:slot` or `op:slot:reader`; a write names the
    // leaf it shares, or none for a new one.
    let script = [
        // Two readers on one version keep it while either holds its pin.
        "write pin:1:1 pin:1:2 plan publish write:0 drop:0:1 plan publish drop:0:2",
        // Its root waits to be retired, and nothing may name it again.
        "plan refuse-pin:1:1 pin:2:2 publish",
        // Its slot is reused while the other reader stays on the next one.
        "write plan publish",
        // The newest root is read cold while its slot is retired and reused.
        "load:3 write:1 plan publish write:1 land",
        // A crash before the next publication reopens the last one; then
        // tail truncation shrinks `indexSlots`, advances `minNewGen`, and
        // post-crash extension mints above the truncated tail's generation.
        "plan crash write:1 plan publish write crash write plan publish crash write plan publish",
        // A snapshot keeps the version two later ones replace, across a
        // crash. Its slots, one free and one past the tail, are passed over
        // until a checkpoint after it leaves.
        "snapshot write plan publish crash write:0 plan publish leave write:0 plan publish write",
    ]
    .join(" ");
    let mut states = vec![run.observe("open", None, 0)];
    for step in script.split_whitespace() {
        let mut parts = step.split(':');
        let op = parts.next().unwrap().replace('-', " ");
        let slot = parts.next().map(|slot| slot.parse().unwrap());
        let reader = parts.next().map_or(0, |reader| reader.parse().unwrap());
        run.step(&op, slot, reader);
        states.push(run.observe(&op, slot, reader));
    }
    same_as_committed(
        "../conformance/pinned_page_reuse.itf.json",
        TRACE,
        &itf("quint_traces/pinned_pages", &states),
    );
}
