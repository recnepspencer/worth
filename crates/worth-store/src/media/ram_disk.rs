//! A simulated device that remembers what a crash would keep.
//!
//! Every artifact has the bytes a reader sees now and the bytes its last
//! sync made durable; the namespace likewise has the names a reader sees and
//! the names the last directory sync made durable. A crash throws away
//! everything volatile, exactly as a power loss would.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard};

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
        let state = self.state();
        state.live.get(name).map(|id| state.nodes[id].data.clone())
    }

    /// Overwrites bytes in place and makes them durable, as bit rot would.
    pub fn corrupt(&self, name: &str, offset: usize, bytes: &[u8]) -> bool {
        let mut state = self.state();
        let Some(id) = state.live.get(name).copied() else {
            return false;
        };
        let node = state.nodes.get_mut(&id).expect("live names point at nodes");
        if offset + bytes.len() > node.data.len() {
            return false;
        }
        node.data[offset..offset + bytes.len()].copy_from_slice(bytes);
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
    pub(crate) fn new_handle(&mut self) -> u64 {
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

    pub(crate) fn unlock(&mut self, handle: u64) {
        if self.lock_holder == Some(handle) {
            self.lock_holder = None;
        }
    }

    fn node(&self, name: &str) -> Result<&Node, Error> {
        self.live
            .get(name)
            .map(|id| &self.nodes[id])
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
        self.nodes.get_mut(&id).expect("live names point at nodes")
    }

    pub(crate) fn read_range(&self, name: &str, offset: u64, len: usize) -> Result<Vec<u8>, Error> {
        let data = &self.node(name)?.data;
        let start = usize::try_from(offset).unwrap_or(usize::MAX);
        let end = start.checked_add(len).filter(|end| *end <= data.len());
        let end = end.ok_or_else(|| Error::corrupt(name, offset, "read past the end"))?;
        Ok(data[start..end].to_vec())
    }

    /// Writes `bytes` at `offset`; `durable_prefix` of them also reach the
    /// platter (a torn write).
    pub(crate) fn write_at(
        &mut self,
        name: &str,
        offset: u64,
        bytes: &[u8],
        durable_prefix: usize,
    ) {
        let node = self.node_mut_or_create(name);
        let start = offset as usize;
        if node.data.len() < start + bytes.len() {
            node.data.resize(start + bytes.len(), 0);
        }
        node.data[start..start + bytes.len()].copy_from_slice(bytes);
        if durable_prefix > 0 {
            let kept = durable_prefix.min(bytes.len());
            if node.synced.len() < start + kept {
                node.synced.resize(start + kept, 0);
            }
            node.synced[start..start + kept].copy_from_slice(&bytes[..kept]);
        }
    }

    pub(crate) fn len(&self, name: &str) -> Option<u64> {
        self.live
            .get(name)
            .map(|id| self.nodes[id].data.len() as u64)
    }

    pub(crate) fn sync(&mut self, name: &str) -> Result<(), Error> {
        let id = *self.live.get(name).ok_or_else(|| Error::NotFound {
            name: name.to_owned(),
        })?;
        let node = self.nodes.get_mut(&id).expect("live names point at nodes");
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

    pub(crate) fn atomic_replace(&mut self, name: &str, bytes: &[u8]) {
        self.next_node += 1;
        let id = self.next_node;
        self.nodes.insert(
            id,
            Node {
                data: bytes.to_vec(),
                synced: bytes.to_vec(),
            },
        );
        self.live.insert(name.to_owned(), id);
        self.sync_namespace(parent_of(name));
    }

    pub(crate) fn truncate(&mut self, name: &str, len: u64) -> Result<(), Error> {
        let id = *self.live.get(name).ok_or_else(|| Error::NotFound {
            name: name.to_owned(),
        })?;
        let node = self.nodes.get_mut(&id).expect("live names point at nodes");
        node.data.resize(len as usize, 0);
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
