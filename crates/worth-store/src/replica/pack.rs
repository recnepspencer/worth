//! One anonymous file for a single-use archive. An ordinary ScratchMedia
//! file per chunk would exhaust the descriptor table on a large Home.
//! Names are logical keys only. Each extent is written once, in order,
//! and only BackupArchive interprets or verifies the completed inventory.
use crate::media::ScratchMedia;
use crate::{AchievedDurability, Error, Media, MediaCounterObserver, SyncStrength, WriterLease};
use std::{collections::BTreeMap, sync::Mutex};
use worth_id::usize_to_u64;

#[derive(Default)]
pub(super) struct Pack {
    file: ScratchMedia,
    index: Mutex<BTreeMap<String, (u64, u64)>>,
}
const BODY: &str = "archive";
impl Pack {
    // Once the verifier releases the archive, the sender consumes its
    // existing index in order, freeing each entry as its last piece leaves.
    pub(super) fn next_name(&self) -> Result<Option<String>, Error> {
        Ok(self
            .index
            .lock()
            .map_err(|_| Error::Poisoned)?
            .first_key_value()
            .map(|(name, _)| name.clone()))
    }
    pub(super) fn sent(&self, name: &str) -> Result<(), Error> {
        self.index
            .lock()
            .map_err(|_| Error::Poisoned)?
            .remove(name)
            .ok_or(Error::ArchiveDiverged)?;
        Ok(())
    }
}
impl Media for Pack {
    fn lock(&self) -> Result<WriterLease, Error> {
        self.file.lock()
    }
    fn read_range(&self, name: &str, offset: u64, len: usize) -> Result<Vec<u8>, Error> {
        let &(start, size) = self
            .index
            .lock()
            .map_err(|_| Error::Poisoned)?
            .get(name)
            .ok_or(Error::ArchiveDiverged)?;
        if offset > size || usize_to_u64(len) > size - offset {
            return Err(Error::ArchiveDiverged);
        }
        self.file.read_range(BODY, start + offset, len)
    }
    fn write_at(&self, name: &str, offset: u64, bytes: &[u8]) -> Result<(), Error> {
        let mut index = self.index.lock().map_err(|_| Error::Poisoned)?;
        let next = self.file.stat(BODY)?.unwrap_or_default();
        let (start, size) = index.entry(name.to_owned()).or_insert((next, 0));
        if *size != offset || start.checked_add(offset) != Some(next) {
            return Err(Error::ArchiveDiverged);
        }
        self.file.write_at(BODY, next, bytes)?;
        *size = size
            .checked_add(usize_to_u64(bytes.len()))
            .ok_or(Error::Exhausted)?;
        Ok(())
    }
    fn stat(&self, name: &str) -> Result<Option<u64>, Error> {
        Ok(self
            .index
            .lock()
            .map_err(|_| Error::Poisoned)?
            .get(name)
            .map(|&(_, size)| size))
    }
    fn list(&self, dir: &str) -> Result<Vec<String>, Error> {
        if !dir.is_empty() {
            return Err(Error::ArchiveState);
        }
        Ok(self
            .index
            .lock()
            .map_err(|_| Error::Poisoned)?
            .keys()
            .cloned()
            .collect())
    }
    fn sync(&self, _name: &str, strength: SyncStrength) -> Result<AchievedDurability, Error> {
        self.file.sync(BODY, strength)
    }
    fn sync_namespace(&self, dir: &str) -> Result<(), Error> {
        self.file.sync_namespace(dir)
    }
    fn atomic_replace(&self, name: &str, bytes: &[u8]) -> Result<(), Error> {
        if self.stat(name)?.is_some() {
            return Err(Error::DirectoryOccupied);
        }
        self.write_at(name, 0, bytes)?;
        crate::media::sync_full(&self.file, BODY)
    }
    fn append(&self, _: &str, _: &[u8]) -> Result<u64, Error> {
        Err(Error::ArchiveState)
    }
    fn truncate(&self, _: &str, _: u64) -> Result<(), Error> {
        Err(Error::ArchiveState)
    }
    fn remove(&self, _: &str) -> Result<(), Error> {
        Err(Error::ArchiveState)
    }
    fn observer(&self) -> MediaCounterObserver {
        self.file.observer()
    }
}
