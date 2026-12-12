//! A simulated device that remembers what a crash would keep.
//!
//! Every artifact has the bytes a reader sees now and the bytes its last
//! sync made durable; the namespace likewise has the names a reader sees and
//! the names the last directory sync made durable. A crash throws away
//! everything volatile, exactly as a power loss would.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard};

use worth_id::usize_to_u64;

use crate::media::seam::parent_of;
use crate::Error;

/// A simulated device shared by every [`crate::RamMedia`] opened on it, so a
/// test can crash one handle and reopen the same bytes with another.
#[derive(Clone, Default)]
pub struct RamDisk {
    state: Arc<Mutex<DiskState>>,
}

#[derive(Default)]
pub(crate) struct DiskState {
    nodes: BTreeMap<u64, Node>,
    next_node: u64,
    live: BTreeMap<String, u64>,
    durable: BTreeMap<String, u64>,
    lock_holder: Option<u64>,
    next_handle: u64,
    crashes: u64,
}

#[derive(Clone, Default)]
struct Node {
    data: Vec<u8>,
    synced: Vec<u8>,
}

impl RamDisk {
    pub fn new() -> Self {
        Self::default()
    }

    /// How many crashes this disk has been through.
    pub fn crashes(&self) -> u64 {
        self.state().crashes
    }

    /// Simulates a power loss: every unsynced byte and undurable name is gone.
    pub fn crash(&self) {
        self.state().crash();
    }

    /// The bytes a reader sees now; `None` when the name does not exist.
    pub fn contents(&self, name: &str) -> Option<Vec<u8>> {
        self.state().node(name).ok().map(|node| node.data.clone())
    }

    /// Overwrites bytes in place and makes them durable, as bit rot would.
    pub fn corrupt(&self, name: &str, offset: usize, bytes: &[u8]) -> bool {
        let mut state = self.state();
        let Ok(node) = state.node_mut(name) else {
            return false;
        };
        let Some(target) = offset
            .checked_add(bytes.len())
            .and_then(|end| node.data.get_mut(offset..end))
        else {
            return false;
        };
        target.copy_from_slice(bytes);
        node.synced = node.data.clone();
        true
    }

    pub(crate) fn state(&self) -> MutexGuard<'_, DiskState> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

impl DiskState {
    pub(super) fn crash_count(&self) -> u64 {
        self.crashes
    }

    pub(super) fn new_handle(&mut self) -> u64 {
        self.next_handle += 1;
        self.next_handle
    }

    pub(crate) fn lock(&mut self, handle: u64) -> Result<(), Error> {
        match self.lock_holder {
            Some(holder) if holder != handle => Err(Error::WriterLocked),
            _ => {
                self.lock_holder = Some(handle);
                Ok(())
            }
        }
    }

    pub(super) fn unlock(&mut self, handle: u64) {
        if self.lock_holder == Some(handle) {
            self.lock_holder = None;
        }
    }

    /// The node a live name points at; a name without one does not exist.
    fn node(&self, name: &str) -> Result<&Node, Error> {
        self.live
            .get(name)
            .and_then(|id| self.nodes.get(id))
            .ok_or_else(|| Error::NotFound {
                name: name.to_owned(),
            })
    }

    fn node_mut(&mut self, name: &str) -> Result<&mut Node, Error> {
        self.live
            .get(name)
            .and_then(|id| self.nodes.get_mut(id))
            .ok_or_else(|| Error::NotFound {
                name: name.to_owned(),
            })
    }

    fn node_mut_or_create(&mut self, name: &str) -> &mut Node {
        let id = match self.live.get(name) {
            Some(id) => *id,
            None => {
                self.next_node += 1;
                let id = self.next_node;
                self.nodes.insert(id, Node::default());
                self.live.insert(name.to_owned(), id);
                id
            }
        };
        self.nodes.entry(id).or_default()
    }

    pub(crate) fn read_range(&self, name: &str, offset: u64, len: usize) -> Result<Vec<u8>, Error> {
        let data = &self.node(name)?.data;
        let start = usize::try_from(offset).unwrap_or(usize::MAX);
        start
            .checked_add(len)
            .and_then(|end| data.get(start..end))
            .map(<[u8]>::to_vec)
            .ok_or_else(|| Error::corrupt(name, offset, "read past the end"))
    }

    /// Writes `bytes` at `offset`; `durable_prefix` of them also reach the
    /// platter (a torn write). An offset past the address space is refused.
    pub(crate) fn write_at(
        &mut self,
        name: &str,
        offset: u64,
        bytes: &[u8],
        durable_prefix: usize,
    ) -> Result<(), Error> {
        let start = usize::try_from(offset).map_err(|_| Error::TooLarge {
            bytes: offset,
            limit: usize_to_u64(usize::MAX),
        })?;
        let durable = bytes.get(..durable_prefix).unwrap_or(bytes);
        let node = self.node_mut_or_create(name);
        overwrite(&mut node.data, start, bytes);
        if !durable.is_empty() {
            overwrite(&mut node.synced, start, durable);
        }
        Ok(())
    }

    pub(crate) fn len(&self, name: &str) -> Option<u64> {
        self.node(name)
            .ok()
            .map(|node| usize_to_u64(node.data.len()))
    }

    pub(crate) fn sync(&mut self, name: &str) -> Result<(), Error> {
        let node = self.node_mut(name)?;
        node.synced = node.data.clone();
        Ok(())
    }

    pub(crate) fn sync_namespace(&mut self, dir: &str) {
        self.durable.retain(|name, _| parent_of(name) != dir);
        for (name, id) in &self.live {
            if parent_of(name) == dir {
                self.durable.insert(name.clone(), *id);
            }
        }
    }

    pub(crate) fn replace_visible(&mut self, name: &str, bytes: &[u8]) {
        self.live.remove(name);
        *self.node_mut_or_create(name) = Node {
            data: bytes.to_vec(),
            synced: bytes.to_vec(),
        };
    }

    pub(crate) fn atomic_replace(&mut self, name: &str, bytes: &[u8]) {
        // The disk lock spans replacement and namespace sync. No handle
        // observes node identity, so reuse the slot instead of retaining
        // an unreachable manifest for every acknowledged cohort.
        *self.node_mut_or_create(name) = Node {
            data: bytes.to_vec(),
            synced: bytes.to_vec(),
        };
        self.sync_namespace(parent_of(name));
    }

    pub(crate) fn truncate(&mut self, name: &str, len: u64) -> Result<(), Error> {
        let new_len = usize::try_from(len).map_err(|_| Error::TooLarge {
            bytes: len,
            limit: usize_to_u64(usize::MAX),
        })?;
        let node = self.node_mut(name)?;
        node.data.resize(new_len, 0);
        node.synced = node.data.clone();
        Ok(())
    }

    pub(crate) fn remove(&mut self, name: &str) {
        self.live.remove(name);
        self.sync_namespace(parent_of(name));
    }

    /// The files and subdirectories directly inside `dir`, sorted.
    pub(crate) fn list(&self, dir: &str) -> Vec<String> {
        let prefix = if dir.is_empty() {
            String::new()
        } else {
            format!("{dir}/")
        };
        let mut names = BTreeSet::new();
        for name in self.live.keys() {
            if let Some(rest) = name.strip_prefix(&prefix) {
                names.insert(rest.split('/').next().unwrap_or(rest).to_owned());
            }
        }
        names.into_iter().collect()
    }

    pub(crate) fn crash(&mut self) {
        self.live = self.durable.clone();
        let referenced: BTreeSet<u64> = self.durable.values().copied().collect();
        self.nodes.retain(|id, _| referenced.contains(id));
        for node in self.nodes.values_mut() {
            node.data = node.synced.clone();
        }
        self.lock_holder = None;
        self.crashes += 1;
    }
}

/// Overwrites `target` from `start` with `bytes`, zero-filling any gap and
/// growing it as needed.
fn overwrite(target: &mut Vec<u8>, start: usize, bytes: &[u8]) {
    let end = start + bytes.len();
    if target.len() < end {
        target.resize(end, 0);
    }
    if let Some(range) = target.get_mut(start..end) {
        range.copy_from_slice(bytes);
    }
}
