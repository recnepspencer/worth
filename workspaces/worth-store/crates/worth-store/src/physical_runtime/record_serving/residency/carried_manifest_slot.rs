//! The carried manifest blocks of a serving residency: the routing and
//! segment-membership frames the last WAL-first commit staged. Each commit's
//! staging replaces them, so they retain at most one commit's carried bytes
//! (`MAX_CARRIED_MANIFEST_BYTES`). Readers share one snapshot rather than
//! taking it, because a commit reads the same blocks while planning its
//! placements and again while planning its successor root. A carry that is
//! replaced or refused costs only the fresh admission it would have skipped;
//! correctness never depends on its presence.

use std::sync::{Arc, Mutex, PoisonError};

use crate::physical_runtime::integrity::CarriedManifestFrames;

#[derive(Default)]
pub(super) struct CarriedManifestSlot(Mutex<Option<Arc<CarriedManifestFrames>>>);

impl CarriedManifestSlot {
    pub(super) fn replace(&self, carried: Option<CarriedManifestFrames>) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = carried.map(Arc::new);
    }

    pub(super) fn snapshot(&self) -> Option<Arc<CarriedManifestFrames>> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}
