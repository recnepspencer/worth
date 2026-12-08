use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

use tokio::sync::{watch, Notify, OwnedSemaphorePermit, Semaphore};
use worth_query_host::facade::admission::authenticated_principal::WorthQueryCancellationSource;

use super::HttpLimits;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Phase {
    Serving,
    Draining,
    Forced,
}

pub(super) enum AdmissionRefused {
    Overloaded,
    Draining,
}

pub(super) struct HttpAdmissionGate {
    // The mutex orders permit acquisition and the phase change at the fence.
    // Keep that transition aligned with HttpAdmissionShutdown.qnt.
    state: Mutex<Admission>,
    phase: watch::Sender<Phase>,
    idle: Notify,
    connections: Arc<Semaphore>,
    requests: Arc<Semaphore>,
}

struct Admission {
    requests: BTreeMap<u64, WorthQueryCancellationSource>,
    next_request: u64,
    open_connections: usize,
    listening: bool,
}

impl HttpAdmissionGate {
    pub(super) fn new(limits: HttpLimits) -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(Admission {
                requests: BTreeMap::new(),
                next_request: 0,
                open_connections: 0,
                listening: false,
            }),
            phase: watch::Sender::new(Phase::Serving),
            idle: Notify::new(),
            connections: Arc::new(Semaphore::new(limits.max_connections)),
            requests: Arc::new(Semaphore::new(limits.max_requests)),
        })
    }

    pub(super) fn subscribe(&self) -> watch::Receiver<Phase> {
        self.phase.subscribe()
    }

    pub(super) fn is_draining(&self) -> bool {
        *self.phase.borrow() != Phase::Serving
    }

    pub(super) fn connection(self: &Arc<Self>) -> Result<ConnectionLease, AdmissionRefused> {
        let mut state = self.state.lock().unwrap();
        if self.is_draining() {
            return Err(AdmissionRefused::Draining);
        }
        let permit = self
            .connections
            .clone()
            .try_acquire_owned()
            .map_err(|_| AdmissionRefused::Overloaded)?;
        state.open_connections += 1;
        Ok(ConnectionLease {
            gate: self.clone(),
            permit: Some(permit),
        })
    }

    pub(super) fn listener(self: &Arc<Self>) -> Result<ConnectionLease, AdmissionRefused> {
        let mut state = self.state.lock().unwrap();
        if self.is_draining() {
            return Err(AdmissionRefused::Draining);
        }
        if state.listening {
            return Err(AdmissionRefused::Overloaded);
        }
        state.listening = true;
        Ok(ConnectionLease {
            gate: self.clone(),
            permit: None,
        })
    }

    pub(super) fn request(self: &Arc<Self>) -> Result<Arc<RequestLease>, AdmissionRefused> {
        let mut state = self.state.lock().unwrap();
        if self.is_draining() {
            return Err(AdmissionRefused::Draining);
        }
        let permit = self
            .requests
            .clone()
            .try_acquire_owned()
            .map_err(|_| AdmissionRefused::Overloaded)?;
        let id = state.next_request;
        state.next_request = id.checked_add(1).ok_or(AdmissionRefused::Overloaded)?;
        let cancellation = WorthQueryCancellationSource::new();
        state.requests.insert(id, cancellation.clone());
        Ok(Arc::new(RequestLease {
            gate: self.clone(),
            id,
            cancellation,
            permit: Some(permit),
        }))
    }

    pub(super) fn begin_drain(&self) -> usize {
        let state = self.state.lock().unwrap();
        self.phase.send_if_modified(|phase| {
            if *phase == Phase::Serving {
                *phase = Phase::Draining;
                true
            } else {
                false
            }
        });
        state.requests.len()
    }

    pub(super) fn force(&self) -> usize {
        let sources = {
            let state = self.state.lock().unwrap();
            self.phase.send_replace(Phase::Forced);
            state.requests.values().cloned().collect::<Vec<_>>()
        };
        for source in &sources {
            source.cancel();
        }
        sources.len()
    }

    pub(super) fn in_flight(&self) -> usize {
        self.state.lock().unwrap().requests.len()
    }

    pub(super) fn cancelled_in_flight(&self) -> usize {
        self.state
            .lock()
            .unwrap()
            .requests
            .values()
            .filter(|source| source.token().is_cancelled())
            .count()
    }

    pub(super) async fn wait_idle(&self) {
        loop {
            {
                let state = self.state.lock().unwrap();
                if state.requests.is_empty() && state.open_connections == 0 && !state.listening {
                    return;
                }
            }
            self.idle.notified().await;
        }
    }
}

pub(crate) struct RequestLease {
    gate: Arc<HttpAdmissionGate>,
    id: u64,
    pub(crate) cancellation: WorthQueryCancellationSource,
    permit: Option<OwnedSemaphorePermit>,
}

impl Drop for RequestLease {
    fn drop(&mut self) {
        let mut state = self.gate.state.lock().unwrap();
        state.requests.remove(&self.id);
        drop(self.permit.take());
        if self.gate.is_draining() {
            self.gate.idle.notify_one();
        }
    }
}

pub(crate) struct ConnectionLease {
    gate: Arc<HttpAdmissionGate>,
    permit: Option<OwnedSemaphorePermit>,
}

impl Drop for ConnectionLease {
    fn drop(&mut self) {
        let mut state = self.gate.state.lock().unwrap();
        if let Some(permit) = self.permit.take() {
            state.open_connections -= 1;
            drop(permit);
        } else {
            state.listening = false;
        }
        if self.gate.is_draining() {
            self.gate.idle.notify_one();
        }
    }
}

impl RequestLease {
    pub(super) fn gate(&self) -> &HttpAdmissionGate {
        &self.gate
    }
}
