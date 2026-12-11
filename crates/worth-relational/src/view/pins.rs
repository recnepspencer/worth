//! The commits still held by public snapshots, including those whose
//! last branch has gone away. Clones share a registration.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use worth_id::CommitId;

use crate::Error;

#[derive(Default)]
pub(crate) struct SnapshotPins(Mutex<BTreeMap<CommitId, usize>>);

pub(super) struct SnapshotPin {
    pins: Arc<SnapshotPins>,
    commit: CommitId,
}

impl SnapshotPins {
    pub(crate) fn commits(&self) -> Result<Vec<CommitId>, Error> {
        Ok(self
            .0
            .lock()
            .map_err(|_| Error::Poisoned)?
            .keys()
            .copied()
            .collect())
    }

    pub(super) fn retain(self: &Arc<Self>, commit: CommitId) -> Result<Arc<SnapshotPin>, Error> {
        let mut pins = self.0.lock().map_err(|_| Error::Poisoned)?;
        *pins.entry(commit).or_default() += 1;
        Ok(Arc::new(SnapshotPin {
            pins: self.clone(),
            commit,
        }))
    }
}

impl Drop for SnapshotPin {
    fn drop(&mut self) {
        let mut pins = self
            .pins
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(count) = pins.get_mut(&self.commit) {
            *count -= 1;
            if *count == 0 {
                pins.remove(&self.commit);
            }
        }
    }
}
