//! Upload custody. A staged upload between requests is parked here under
//! its lease, with the principal that started it and an admission lease
//! permit. Parking checks the gate under the table lock, and the drain
//! takes every parked upload under the same lock after it closed the gate,
//! so an upload is either parked before the drain takes it or aborted by
//! its own request: no lease outlives the drain. A staged upload that is
//! dropped without a commit aborts, releasing its store lease, so a
//! cancelled request leaks none either.

use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

use worth_query_host::{BlobRef, BlobUpload, EntityId, Error as HostError};

use crate::admission::{AdmissionPermit, AdmissionPhase, HttpAdmissionGate};

/// One staged upload and the admission permit counting its lease.
pub(crate) struct Staged {
    upload: Option<BlobUpload>,
    _lease: AdmissionPermit,
}

impl Staged {
    pub(crate) fn new(upload: BlobUpload, lease: AdmissionPermit) -> Self {
        Self {
            upload: Some(upload),
            _lease: lease,
        }
    }

    /// The store lease, the upload's id on the wire.
    pub(crate) fn lease(&self) -> u64 {
        self.upload
            .as_ref()
            .map_or(0, |upload| upload.lease().get())
    }

    /// Bytes pushed so far.
    pub(crate) fn len(&self) -> u64 {
        self.upload.as_ref().map_or(0, BlobUpload::len)
    }

    pub(crate) fn push(&mut self, bytes: &[u8]) -> Result<(), HostError> {
        match &mut self.upload {
            Some(upload) => upload.push(bytes),
            None => Err(HostError::Unsupported {
                item: "upload",
                why: "the upload already ended",
            }),
        }
    }

    /// Seals the upload: the reference a row stores.
    pub(crate) fn commit(mut self) -> Result<BlobRef, HostError> {
        match self.upload.take() {
            Some(upload) => upload.commit(),
            None => Err(HostError::Unsupported {
                item: "upload",
                why: "the upload already ended",
            }),
        }
    }
}

impl Drop for Staged {
    fn drop(&mut self) {
        if let Some(upload) = self.upload.take() {
            // An abort that fails leaves the lease to the store's own
            // reclamation; there is no caller left to tell.
            match upload.abort() {
                Ok(()) | Err(_) => {}
            }
        }
    }
}

/// The uploads parked between requests, by lease.
#[derive(Default)]
pub(crate) struct UploadTable {
    parked: Mutex<BTreeMap<u64, (EntityId, Staged)>>,
}

impl UploadTable {
    fn parked(&self) -> MutexGuard<'_, BTreeMap<u64, (EntityId, Staged)>> {
        self.parked.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Parks `staged` for `principal` while `gate` is open; once it drains
    /// the upload is aborted instead. Answers whether it was parked.
    pub(crate) fn park(
        &self,
        gate: &HttpAdmissionGate,
        principal: EntityId,
        staged: Staged,
    ) -> bool {
        let mut parked = self.parked();
        match gate.snapshot().phase {
            AdmissionPhase::Open => {
                parked.insert(staged.lease(), (principal, staged));
                true
            }
            AdmissionPhase::Draining | AdmissionPhase::Closed => {
                drop(parked);
                drop(staged);
                false
            }
        }
    }

    /// Takes `principal`'s upload of `lease` out of the table; another
    /// principal's lease is absent to it.
    pub(crate) fn take(&self, lease: u64, principal: EntityId) -> Option<Staged> {
        let mut parked = self.parked();
        match parked.get(&lease) {
            Some((holder, _)) if *holder == principal => {
                parked.remove(&lease).map(|(_, staged)| staged)
            }
            Some(_) | None => None,
        }
    }

    /// Aborts every parked upload; answers how many. Call after the gate
    /// left the open phase, so nothing parks again.
    pub(crate) fn abort_all(&self) -> usize {
        let taken = std::mem::take(&mut *self.parked());
        let count = taken.len();
        drop(taken);
        count
    }
}
