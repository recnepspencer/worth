//! Deterministic barriers for the concurrency courts: a [`Gate`] parks the
//! first thread that reaches it once armed until the test releases it, and
//! [`GatedMedia`] puts a gate in front of one kind of media operation. No
//! test sleeps or polls: each waits on a condition variable for the exact
//! state it needs, and a wait that a deadlock would make endless is bounded
//! by a channel deadline that only ever fails the test.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use worth_store::{
    AchievedDurability, Error, Media, MediaCounterObserver, MediaOp, RamDisk, RamMedia,
    SyncStrength,
};

/// How long a test waits for work that must finish before it calls a
/// deadlock: far beyond any honest run, so it never fires on a slow host.
pub(crate) const DEADLOCK: Duration = Duration::from_secs(120);

#[derive(Default)]
struct GateState {
    armed: bool,
    parked: bool,
    released: bool,
}

/// Parks the first thread to [`Gate::pass`] after [`Gate::arm`] until
/// [`Gate::release`]; every other passer goes straight through.
#[derive(Default)]
pub(crate) struct Gate {
    state: Mutex<GateState>,
    changed: Condvar,
}

impl Gate {
    pub(crate) fn arm(&self) {
        let mut state = self.state.lock().unwrap();
        *state = GateState {
            armed: true,
            ..GateState::default()
        };
    }

    /// Called at the gated point.
    pub(crate) fn pass(&self) {
        let mut state = self.state.lock().unwrap();
        if !std::mem::take(&mut state.armed) {
            return;
        }
        state.parked = true;
        self.changed.notify_all();
        while !state.released {
            state = self.changed.wait(state).unwrap();
        }
    }

    /// Waits until a thread is parked at the gate.
    pub(crate) fn await_parked(&self) {
        let mut state = self.state.lock().unwrap();
        while !state.parked {
            state = self.changed.wait(state).unwrap();
        }
    }

    pub(crate) fn release(&self) {
        self.state.lock().unwrap().released = true;
        self.changed.notify_all();
    }
}

/// Which media operation a [`GatedMedia`] gates.
#[derive(Clone, Copy)]
pub(crate) enum Gated {
    ArchiveSync,
    /// A sync of the write-ahead log.
    WalSync,
    WalRead,
    BlobRead,
    BlobSync,
    /// A replacement of a blob segment's index file.
    BlobIndex,
    Manifest,
    PublishedManifest,
    /// A spill of the in-memory WAL tail.
    WalAppend,
    /// A write to the page file: what a checkpoint's flush does first.
    PageWrite,
    /// Count completed reads by artifact on a cold open without parking.
    RecoveryReads,
    /// Apply [`GatedMedia::fail_next`] to namespace syncs of one directory.
    Adopt(&'static str),
}

/// A [`RamMedia`] with a [`Gate`] in front of one kind of operation, whose
/// process can lose power: from then on every operation is refused.
pub(crate) struct GatedMedia {
    inner: RamMedia,
    gated: Gated,
    gate: Arc<Gate>,
    pub(crate) synced: Gate,
    pub(crate) tear_wal: AtomicBool,
    pub(crate) pages: Gate,
    pub(crate) retirement: Gate,
    panic_at: AtomicUsize,
    pub(crate) before_panic: Gate,
    dead: AtomicBool,
    pub(crate) reads: Mutex<BTreeMap<String, usize>>,
    fault: Mutex<Option<(MediaOp, Error)>>,
    pub(crate) lose_manifest_reply: AtomicBool,
}

impl GatedMedia {
    pub(crate) fn new(disk: &RamDisk, gated: Gated, gate: &Arc<Gate>) -> Arc<Self> {
        Arc::new(Self {
            inner: RamMedia::new(disk),
            gated,
            gate: Arc::clone(gate),
            synced: Gate::default(),
            tear_wal: AtomicBool::new(false),
            pages: Gate::default(),
            retirement: Gate::default(),
            panic_at: AtomicUsize::new(0),
            before_panic: Gate::default(),
            dead: AtomicBool::new(false),
            reads: Mutex::default(),
            fault: Mutex::default(),
            lose_manifest_reply: AtomicBool::new(false),
        })
    }

    /// The power fails: `disk` loses every unsynced byte, and this handle
    /// writes nothing more, as the process that held it is gone.
    pub(crate) fn power_loss(&self, disk: &RamDisk) {
        self.dead.store(true, Ordering::SeqCst);
        disk.crash();
    }

    pub(crate) fn fail_next(&self, op: MediaOp, error: Error) {
        *self.fault.lock().unwrap() = Some((op, error));
    }

    pub(crate) fn panic_on_wal_append(&self, nth: usize) {
        self.panic_at.store(nth, Ordering::SeqCst);
    }

    fn check_fault(&self, op: MediaOp) -> Result<(), Error> {
        let mut fault = self.fault.lock().unwrap();
        if let Some((_, error)) = fault.take_if(|(which, _)| *which == op) {
            return Err(error);
        }
        Ok(())
    }

    fn alive(&self) -> Result<(), Error> {
        match self.dead.load(Ordering::SeqCst) {
            true => Err(Error::Crashed),
            false => Ok(()),
        }
    }

    fn page_write(&self, name: &str) -> Result<(), Error> {
        if name.starts_with("pages/") {
            self.pages.pass();
            if matches!(self.gated, Gated::PageWrite) {
                self.gate.pass();
            }
        }
        self.alive()
    }
}

impl Media for GatedMedia {
    fn lock(&self) -> Result<worth_store::WriterLease, Error> {
        self.inner.lock()
    }

    fn exclude_readers(&self, name: &str) -> Result<Option<worth_store::ReaderExclusion>, Error> {
        self.inner.exclude_readers(name)
    }

    fn read_range(&self, name: &str, offset: u64, len: usize) -> Result<Vec<u8>, Error> {
        if matches!(self.gated, Gated::WalRead) && name.starts_with("wal/") {
            self.gate.pass();
        }
        if matches!(self.gated, Gated::BlobRead) && name.starts_with("blobs/") {
            self.gate.pass();
        }
        let bytes = self.inner.read_range(name, offset, len)?;
        if matches!(self.gated, Gated::RecoveryReads) {
            *self
                .reads
                .lock()
                .unwrap()
                .entry(name.to_owned())
                .or_default() += bytes.len();
        }
        Ok(bytes)
    }

    fn write_at(&self, name: &str, offset: u64, bytes: &[u8]) -> Result<(), Error> {
        self.page_write(name)?;
        if name == "durable_tail" {
            self.check_fault(MediaOp::AtomicReplace)?;
            if self.lose_manifest_reply.swap(false, Ordering::SeqCst) {
                self.inner.write_at(name, offset, bytes)?;
                self.inner.sync(name, SyncStrength::Full)?;
                return Err(Error::Crashed);
            }
            if matches!(self.gated, Gated::Manifest) {
                self.gate.pass();
                self.alive()?;
            }
        }
        self.inner.write_at(name, offset, bytes)
    }

    fn append(&self, name: &str, bytes: &[u8]) -> Result<u64, Error> {
        self.page_write(name)?;
        if matches!(self.gated, Gated::WalAppend) && name.starts_with("wal") && !bytes.is_empty() {
            self.gate.pass();
        }
        self.check_fault(MediaOp::Append)?;
        if name.starts_with("wal")
            && self
                .panic_at
                .try_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1))
                == Ok(1)
        {
            self.before_panic.pass();
            panic!("interrupted WAL append");
        }
        if name.starts_with("wal")
            && !bytes.is_empty()
            && self.tear_wal.swap(false, Ordering::SeqCst)
        {
            self.inner.append(name, &bytes[..bytes.len() / 2])?;
            self.inner.sync(name, SyncStrength::Full)?;
            self.dead.store(true, Ordering::SeqCst);
            return Err(Error::Crashed);
        }
        self.alive()?;
        self.inner.append(name, bytes)
    }

    fn sync(&self, name: &str, strength: SyncStrength) -> Result<AchievedDurability, Error> {
        if matches!(self.gated, Gated::ArchiveSync) && name.contains("-1-") {
            self.gate.pass();
        }
        if matches!(self.gated, Gated::WalSync) && name.starts_with("wal") {
            self.gate.pass();
        }
        if matches!(self.gated, Gated::BlobSync) && name.starts_with("blobs/segments/") {
            self.gate.pass();
        }
        self.alive()?;
        if name != "durable_tail" {
            self.check_fault(MediaOp::Sync)?;
        }
        let achieved = self.inner.sync(name, strength)?;
        if name.starts_with("wal") {
            self.synced.pass();
            self.alive()?;
        }
        if name == "durable_tail" && matches!(self.gated, Gated::PublishedManifest) {
            self.gate.pass();
        }
        Ok(achieved)
    }

    fn sync_namespace(&self, dir: &str) -> Result<(), Error> {
        self.alive()?;
        if matches!(self.gated, Gated::Adopt(adopted) if adopted == dir) {
            self.check_fault(MediaOp::SyncNamespace)?;
        }
        self.inner.sync_namespace(dir)
    }

    fn atomic_replace(&self, name: &str, bytes: &[u8]) -> Result<(), Error> {
        self.page_write(name)?;
        if matches!(self.gated, Gated::BlobIndex) && name.starts_with("blobs/") {
            self.gate.pass();
        }
        if name == "manifest" {
            self.check_fault(MediaOp::AtomicReplace)?;
            if self.lose_manifest_reply.swap(false, Ordering::SeqCst) {
                self.inner.atomic_replace(name, bytes)?;
                return Err(Error::Crashed);
            }
            if matches!(self.gated, Gated::Manifest) {
                self.gate.pass();
                self.alive()?;
            }
        }
        self.inner.atomic_replace(name, bytes)?;
        if name == "manifest" && matches!(self.gated, Gated::PublishedManifest) {
            self.gate.pass();
        }
        Ok(())
    }

    fn truncate(&self, name: &str, len: u64) -> Result<(), Error> {
        self.alive()?;
        self.inner.truncate(name, len)
    }

    fn remove(&self, name: &str) -> Result<(), Error> {
        self.alive()?;
        self.retirement.pass();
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

/// Work running on its own thread, whose result the test collects — or
/// calls a deadlock once [`DEADLOCK`] passes without it.
pub(crate) struct Running<T> {
    done: Receiver<T>,
    thread: JoinHandle<()>,
    result: Option<T>,
}

pub(crate) fn spawn<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Running<T> {
    let (sender, done) = channel();
    let thread = std::thread::spawn(move || {
        // A test that already failed may have stopped listening.
        drop(sender.send(work()));
    });
    Running {
        done,
        thread,
        result: None,
    }
}

impl<T> Running<T> {
    /// The work's result; a deadlock fails the test.
    pub(crate) fn finish(mut self, what: &str) -> T {
        let result = match self.result.take() {
            Some(result) => result,
            None => self
                .done
                .recv_timeout(DEADLOCK)
                .unwrap_or_else(|_| panic!("{what} never finished: a deadlock")),
        };
        self.thread.join().unwrap();
        result
    }

    /// Give a worker released from a known barrier time to expose a premature return.
    pub(crate) fn assert_pending(&self) {
        assert!(self.result.is_none());
        assert!(matches!(
            self.done.recv_timeout(Duration::from_millis(100)),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout)
        ));
    }

    /// Whether the work finished already, without waiting.
    pub(crate) fn finished(&mut self) -> bool {
        if self.result.is_none() {
            self.result = self.done.try_recv().ok();
        }
        self.result.is_some()
    }
}
