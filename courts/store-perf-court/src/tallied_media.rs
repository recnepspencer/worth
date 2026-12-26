//! A media wrapper that tallies operations per artifact class.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use worth_store::{AchievedDurability, Error, Media, MediaCounterObserver, SyncStrength};

/// The class an artifact name falls in: `manifest`, `wal`, `pages/index`,
/// `pages/slots`, or the first two segments (`blobs/objects`, ...).
fn artifact_class(name: &str) -> String {
    if name.starts_with("wal/") || name == "wal" {
        return "wal".to_owned();
    }
    if name.starts_with("pages/index") {
        return "pages/index".to_owned();
    }
    if name.starts_with("pages/blocks-") {
        return "pages/blocks".to_owned();
    }
    if name.starts_with("pages/children-") {
        return "pages/children".to_owned();
    }
    if name.starts_with("pages/slots") {
        return "pages/slots".to_owned();
    }
    name.split('/').take(2).collect::<Vec<_>>().join("/")
}

/// Operation counts keyed by `(operation, artifact class)`.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct MediaTally(BTreeMap<(&'static str, String), u64>);

impl MediaTally {
    /// How many `op`s touched `class`.
    pub fn count(&self, op: &str, class: &str) -> u64 {
        self.0
            .iter()
            .filter(|((o, c), _)| *o == op && c == class)
            .map(|(_, n)| n)
            .sum()
    }

    /// How many `op`s touched any artifact.
    pub fn total(&self, op: &str) -> u64 {
        self.0
            .iter()
            .filter(|((o, _), _)| *o == op)
            .map(|(_, n)| n)
            .sum()
    }

    /// The operations of `self` and `other` together.
    pub fn plus(&self, other: &Self) -> Self {
        let mut sum = self.0.clone();
        for (key, n) in &other.0 {
            *sum.entry(key.clone()).or_default() += n;
        }
        Self(sum)
    }

    /// The operations performed between `earlier` and `self`.
    pub fn since(&self, earlier: &Self) -> Self {
        let mut spent = self.0.clone();
        for (key, n) in &earlier.0 {
            if let Some(now) = spent.get_mut(key) {
                *now -= n;
            }
        }
        spent.retain(|_, n| *n > 0);
        Self(spent)
    }
}

/// Wraps a media and tallies every operation the store sends through it.
pub struct TalliedMedia<M> {
    inner: M,
    tally: Arc<Mutex<MediaTally>>,
}

impl<M: Media> TalliedMedia<M> {
    pub fn new(inner: M) -> Self {
        Self {
            inner,
            tally: Arc::default(),
        }
    }

    /// A handle that reads the tally after the media has moved into a store.
    pub fn tally(&self) -> impl Fn() -> MediaTally + use<M> {
        let tally = self.tally.clone();
        move || tally.lock().expect("tally lock").clone()
    }

    fn note(&self, op: &'static str, name: &str) {
        let mut tally = self.tally.lock().expect("tally lock");
        *tally.0.entry((op, artifact_class(name))).or_default() += 1;
    }
}

impl<M: Media> Media for TalliedMedia<M> {
    fn lock(&self) -> Result<worth_store::WriterLease, Error> {
        self.inner.lock()
    }

    fn exclude_readers(&self, name: &str) -> Result<Option<worth_store::ReaderExclusion>, Error> {
        self.inner.exclude_readers(name)
    }

    fn read_range(&self, name: &str, offset: u64, len: usize) -> Result<Vec<u8>, Error> {
        self.note("read", name);
        self.inner.read_range(name, offset, len)
    }

    fn write_at(&self, name: &str, offset: u64, bytes: &[u8]) -> Result<(), Error> {
        self.note("write", name);
        self.inner.write_at(name, offset, bytes)
    }

    fn append(&self, name: &str, bytes: &[u8]) -> Result<u64, Error> {
        self.note("write", name);
        self.inner.append(name, bytes)
    }

    fn sync(&self, name: &str, strength: SyncStrength) -> Result<AchievedDurability, Error> {
        self.note("sync", name);
        self.inner.sync(name, strength)
    }

    fn sync_namespace(&self, dir: &str) -> Result<(), Error> {
        self.note("sync", dir);
        self.inner.sync_namespace(dir)
    }

    fn atomic_replace(&self, name: &str, bytes: &[u8]) -> Result<(), Error> {
        self.note("replace", name);
        self.inner.atomic_replace(name, bytes)
    }

    fn truncate(&self, name: &str, len: u64) -> Result<(), Error> {
        self.note("truncate", name);
        self.inner.truncate(name, len)
    }

    fn remove(&self, name: &str) -> Result<(), Error> {
        self.note("remove", name);
        self.inner.remove(name)
    }

    fn list(&self, dir: &str) -> Result<Vec<String>, Error> {
        self.note("list", dir);
        self.inner.list(dir)
    }

    fn stat(&self, name: &str) -> Result<Option<u64>, Error> {
        self.note("stat", name);
        self.inner.stat(name)
    }

    fn observer(&self) -> MediaCounterObserver {
        self.inner.observer()
    }
}
