//! Roots still readable after publication moves on. Register under the
//! published-root read lock. Cloned views share one registration.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use worth_id::CommitId;

use super::DbRoot;
use crate::Error;

#[derive(Clone)]
// v2-guard: plain-data
pub struct Retained {
    pub commit: Option<CommitId>,
    pub records: Option<Arc<DbRoot>>,
}

#[derive(Default)]
struct Registry {
    next: u64,
    roots: BTreeMap<u64, Retained>,
}

#[derive(Default)]
pub struct SnapshotPins {
    registry: Mutex<Registry>,
    pub(super) births: super::birth::Issued,
}

pub struct SnapshotPin {
    pins: Arc<SnapshotPins>,
    id: u64,
}

impl SnapshotPins {
    pub fn retained(&self) -> Result<Vec<Retained>, Error> {
        let registry = self.registry.lock().map_err(|_| Error::Poisoned)?;
        Ok(registry.roots.values().cloned().collect())
    }

    pub fn retain(
        self: &Arc<Self>,
        commit: Option<CommitId>,
        records: Option<Arc<DbRoot>>,
    ) -> Result<Arc<SnapshotPin>, Error> {
        let mut registry = self.registry.lock().map_err(|_| Error::Poisoned)?;
        let id = registry.next;
        registry.next = id.checked_add(1).ok_or(Error::Corrupt("snapshot count"))?;
        registry.roots.insert(id, Retained { commit, records });
        Ok(Arc::new(SnapshotPin {
            pins: self.clone(),
            id,
        }))
    }
}

impl SnapshotPin {
    pub fn belongs_to(&self, pins: &Arc<SnapshotPins>) -> bool {
        Arc::ptr_eq(&self.pins, pins)
    }

    pub(super) fn registry(&self) -> &Arc<SnapshotPins> {
        &self.pins
    }
}

impl Drop for SnapshotPin {
    fn drop(&mut self) {
        let mut registry = self
            .pins
            .registry
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        registry.roots.remove(&self.id);
    }
}
