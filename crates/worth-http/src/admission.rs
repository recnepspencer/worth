//! The admission gate: `Open -> Draining -> Closed`, counting what it
//! admitted. Only an open gate admits a request, a live stream or an
//! upload lease, and the phase check and the count move together under
//! one lock, so nothing is admitted after the drain begins. The gate
//! closes only once nothing it admitted is held. Every holder releases on
//! drop, so an aborted or cancelled request never leaks a count.
//!
//! `proofs/quint/HttpAdmissionShutdown.qnt` models this gate together
//! with the upload parking rule and the drain of streams and parked
//! leases; `tests/suite/admission_trace.rs` records its conformance trace
//! from a live server.

use std::sync::Arc;

use tokio::sync::watch;

use crate::error::Error;

/// Where the gate is in its life.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AdmissionPhase {
    /// Admits new work.
    Open,
    /// Admits nothing new; what it admitted finishes or is released.
    Draining,
    /// Nothing is held and nothing is admitted again.
    Closed,
}

/// What a permit holds the gate open for.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AdmissionKind {
    /// One request, until its response is produced or its body ends.
    Request,
    /// One live change stream, until it ends.
    Stream,
    /// One staged upload lease, until it is committed or aborted.
    Lease,
}

/// The gate's phase and what it holds now.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AdmissionSnapshot {
    pub phase: AdmissionPhase,
    pub requests: u64,
    pub streams: u64,
    pub leases: u64,
}

impl AdmissionSnapshot {
    const OPEN: Self = Self {
        phase: AdmissionPhase::Open,
        requests: 0,
        streams: 0,
        leases: 0,
    };

    /// Whether nothing admitted is held.
    pub fn is_idle(&self) -> bool {
        self.requests == 0 && self.streams == 0 && self.leases == 0
    }

    fn count(&mut self, kind: AdmissionKind) -> &mut u64 {
        match kind {
            AdmissionKind::Request => &mut self.requests,
            AdmissionKind::Stream => &mut self.streams,
            AdmissionKind::Lease => &mut self.leases,
        }
    }
}

/// The server's admission gate. Cheap to clone; clones share one gate.
#[derive(Clone)]
pub struct HttpAdmissionGate {
    state: Arc<watch::Sender<AdmissionSnapshot>>,
}

impl Default for HttpAdmissionGate {
    fn default() -> Self {
        Self::new()
    }
}

impl HttpAdmissionGate {
    /// An open gate holding nothing.
    pub fn new() -> Self {
        Self {
            state: Arc::new(watch::Sender::new(AdmissionSnapshot::OPEN)),
        }
    }

    /// Admits one `kind` while the gate is open; [`Error::Draining`] once
    /// it drains. The permit releases its count when dropped.
    pub fn admit(&self, kind: AdmissionKind) -> Result<AdmissionPermit, Error> {
        let admitted = self.state.send_if_modified(|state| match state.phase {
            AdmissionPhase::Open => {
                let count = state.count(kind);
                *count = count.saturating_add(1);
                true
            }
            AdmissionPhase::Draining | AdmissionPhase::Closed => false,
        });
        match admitted {
            true => Ok(AdmissionPermit {
                state: self.state.clone(),
                kind,
            }),
            false => Err(Error::Draining),
        }
    }

    /// Begins the drain; answers whether this call moved the gate from
    /// open.
    pub fn drain(&self) -> bool {
        self.state.send_if_modified(|state| match state.phase {
            AdmissionPhase::Open => {
                state.phase = AdmissionPhase::Draining;
                true
            }
            AdmissionPhase::Draining | AdmissionPhase::Closed => false,
        })
    }

    /// Closes a draining gate that holds nothing; answers whether it is
    /// closed now.
    pub fn close(&self) -> bool {
        self.state.send_if_modified(|state| {
            let closable = state.phase == AdmissionPhase::Draining && state.is_idle();
            if closable {
                state.phase = AdmissionPhase::Closed;
            }
            closable
        });
        self.snapshot().phase == AdmissionPhase::Closed
    }

    pub fn snapshot(&self) -> AdmissionSnapshot {
        *self.state.borrow()
    }

    /// Waits until the gate's state satisfies `ready`. Never holds the
    /// gate's lock across the wait.
    pub async fn wait_for(&self, ready: impl FnMut(&AdmissionSnapshot) -> bool) {
        let mut watching = self.state.subscribe();
        // The sender lives in `self`, so the wait ends only by `ready`;
        // a closed channel (impossible here) simply ends the wait.
        drop(watching.wait_for(ready).await);
    }

    /// A receiver that sees every phase change, for long-lived holders
    /// that must end when the gate drains.
    pub(crate) fn watch(&self) -> watch::Receiver<AdmissionSnapshot> {
        self.state.subscribe()
    }
}

/// One admitted request, stream or lease; dropping it releases it.
pub struct AdmissionPermit {
    state: Arc<watch::Sender<AdmissionSnapshot>>,
    kind: AdmissionKind,
}

impl AdmissionPermit {
    pub fn kind(&self) -> AdmissionKind {
        self.kind
    }
}

impl Drop for AdmissionPermit {
    fn drop(&mut self) {
        let kind = self.kind;
        self.state.send_modify(|state| {
            let count = state.count(kind);
            *count = count.saturating_sub(1);
        });
    }
}

/// Resolves once `gate` leaves the open phase.
pub(crate) async fn drained(watching: &mut watch::Receiver<AdmissionSnapshot>) {
    if watching
        .wait_for(|state| state.phase != AdmissionPhase::Open)
        .await
        .is_err()
    {
        // The gate is gone: nothing is admitted any more either.
    }
}
