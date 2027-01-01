//! Lose just the acknowledgement of the next durable WAL sync.
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use worth_store::{
    AchievedDurability, Error, Media, MediaCounterObserver, RamDisk, RamMedia, SyncStrength,
    WriterLease,
};

pub struct LoseReply {
    disk: RamMedia,
    armed: Arc<AtomicUsize>,
}

pub fn on(disk: &RamDisk) -> (LoseReply, impl FnOnce(usize) + use<>) {
    let armed = Arc::new(AtomicUsize::new(0));
    (
        LoseReply {
            disk: RamMedia::new(disk),
            armed: armed.clone(),
        },
        move |sync| armed.store(sync, Ordering::SeqCst),
    )
}

pub fn check(reply: &[u8]) -> super::bank::Test {
    let reply = std::str::from_utf8(reply)?;
    assert!(reply.starts_with("HTTP/1.1 503 "), "{reply}");
    let (_, body) = reply.split_once("\r\n\r\n").ok_or("missing problem")?;
    let value: serde_json::Value = serde_json::from_str(body)?;
    assert_eq!(value.get("code").ok_or("code")?, "INDETERMINATE");
    assert_eq!(
        value.get("retryable").and_then(serde_json::Value::as_bool),
        Some(false)
    );
    assert!(value.get("say").is_none() && value.get("refusal").is_none());
    Ok(())
}

impl Media for LoseReply {
    fn append(&self, name: &str, bytes: &[u8]) -> Result<u64, Error> {
        self.disk.append(name, bytes)
    }
    fn sync(&self, name: &str, strength: SyncStrength) -> Result<AchievedDurability, Error> {
        let achieved = self.disk.sync(name, strength)?;
        if name.starts_with("wal/")
            && self
                .armed
                .try_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1))
                == Ok(1)
        {
            return Err(Error::Crashed);
        }
        Ok(achieved)
    }
    fn lock(&self) -> Result<WriterLease, Error> {
        self.disk.lock()
    }
    fn exclude_readers(&self, name: &str) -> Result<Option<worth_store::ReaderExclusion>, Error> {
        self.disk.exclude_readers(name)
    }

    fn read_range(&self, name: &str, offset: u64, len: usize) -> Result<Vec<u8>, Error> {
        self.disk.read_range(name, offset, len)
    }
    fn write_at(&self, name: &str, offset: u64, bytes: &[u8]) -> Result<(), Error> {
        self.disk.write_at(name, offset, bytes)
    }
    fn sync_namespace(&self, dir: &str) -> Result<(), Error> {
        self.disk.sync_namespace(dir)
    }
    fn atomic_replace(&self, name: &str, bytes: &[u8]) -> Result<(), Error> {
        self.disk.atomic_replace(name, bytes)
    }
    fn truncate(&self, name: &str, len: u64) -> Result<(), Error> {
        self.disk.truncate(name, len)
    }
    fn remove(&self, name: &str) -> Result<(), Error> {
        self.disk.remove(name)
    }
    fn list(&self, dir: &str) -> Result<Vec<String>, Error> {
        self.disk.list(dir)
    }
    fn stat(&self, name: &str) -> Result<Option<u64>, Error> {
        self.disk.stat(name)
    }
    fn observer(&self) -> MediaCounterObserver {
        self.disk.observer()
    }
}
