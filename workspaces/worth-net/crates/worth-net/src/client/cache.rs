use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
    time::Duration,
};

use ring::rand::{SecureRandom, SystemRandom};
use tokio::{
    sync::Notify,
    task::JoinHandle,
    time::{sleep_until, Instant},
};
use zeroize::Zeroizing;

use crate::projection::{verify_lease, ProjectionLease, ProjectionLeaseError};

/// One outstanding freshness challenge. The start instant is owned by
/// the client, so a delayed lease cannot extend its lifetime.
pub struct ProjectionLeaseRequest {
    nonce: [u8; 32],
    sent_at: Instant,
}

impl ProjectionLeaseRequest {
    pub fn new() -> Result<Self, ProjectionCacheError> {
        let mut nonce = [0; 32];
        SystemRandom::new()
            .fill(&mut nonce)
            .map_err(|_| ProjectionCacheError::Entropy)?;
        Ok(Self {
            nonce,
            sent_at: Instant::now(),
        })
    }

    pub fn challenge(&self) -> [u8; 32] {
        self.nonce
    }

    fn deadline(&self, ttl: Duration, now: Instant) -> Result<Instant, ProjectionCacheError> {
        let expires_at = self
            .sent_at
            .checked_add(ttl)
            .ok_or(ProjectionCacheError::LeaseExpired)?;
        if now >= expires_at {
            return Err(ProjectionCacheError::LeaseExpired);
        }
        Ok(expires_at)
    }
}

/// Owns the decoded projection's serialized rows in zeroizing storage.
/// Each cache is scoped to one live subscription.
pub struct ProjectionCache<Key> {
    state: Arc<CacheState<Key>>,
    signer: [u8; 32],
    maximum_ttl: Duration,
    expiry: JoinHandle<()>,
}

struct CacheState<Key> {
    view: Mutex<CacheView<Key>>,
    changed: Notify,
}

struct CacheView<Key> {
    state: CachePhase,
    latest_request: Option<Instant>,
    rows: BTreeMap<Key, Zeroizing<Vec<u8>>>,
}

enum CachePhase {
    Empty,
    Active { expires_at: Instant },
    Revoked,
}

impl<Key: Ord + Send + 'static> ProjectionCache<Key> {
    pub fn new(signer: [u8; 32], maximum_ttl: Duration) -> Self {
        let state = Arc::new(CacheState {
            view: Mutex::new(CacheView {
                state: CachePhase::Empty,
                latest_request: None,
                rows: BTreeMap::new(),
            }),
            changed: Notify::new(),
        });
        let expiry = tokio::spawn(expire(state.clone()));
        Self {
            state,
            signer,
            maximum_ttl,
            expiry,
        }
    }

    /// Replace a snapshot and consume its matching lease challenge.
    pub fn replace_snapshot(
        &self,
        request: ProjectionLeaseRequest,
        lease: &ProjectionLease,
        rows: BTreeMap<Key, Zeroizing<Vec<u8>>>,
    ) -> Result<(), ProjectionCacheError> {
        let ttl = verify_lease(lease, &self.signer, &request.nonce)
            .map_err(ProjectionCacheError::Lease)?;
        if ttl > self.maximum_ttl {
            return Err(ProjectionCacheError::Lease(
                ProjectionLeaseError::InvalidTtl,
            ));
        }
        let mut view = self.state.view.lock().unwrap();
        if matches!(view.state, CachePhase::Revoked) {
            return Err(ProjectionCacheError::Revoked);
        }
        if view
            .latest_request
            .is_some_and(|latest| request.sent_at <= latest)
        {
            return Err(ProjectionCacheError::OutOfOrderLease);
        }
        let expires_at = request.deadline(ttl, Instant::now())?;
        view.latest_request = Some(request.sent_at);
        view.rows = rows;
        view.state = CachePhase::Active { expires_at };
        self.state.changed.notify_one();
        Ok(())
    }

    /// Copy a row while its lease is active. The returned copy also zeroizes
    /// on drop and is owned by the caller.
    pub fn read(&self, key: &Key) -> Result<Option<Zeroizing<Vec<u8>>>, ProjectionCacheError> {
        let mut view = self.state.view.lock().unwrap();
        view.expire_if_due(Instant::now());
        match view.state {
            CachePhase::Active { .. } => Ok(view.rows.get(key).cloned()),
            CachePhase::Empty => Err(ProjectionCacheError::LeaseExpired),
            CachePhase::Revoked => Err(ProjectionCacheError::Revoked),
        }
    }

    /// Discard withdrawn records immediately, including their retained bytes.
    pub fn withdraw(&self, keys: impl IntoIterator<Item = Key>) {
        let mut view = self.state.view.lock().unwrap();
        for key in keys {
            view.rows.remove(&key);
        }
    }

    pub(super) fn apply(
        &self,
        upserts: BTreeMap<Key, Zeroizing<Vec<u8>>>,
        withdraws: impl IntoIterator<Item = Key>,
    ) -> Result<(), ProjectionCacheError> {
        let mut view = self.state.view.lock().unwrap();
        view.expire_if_due(Instant::now());
        match view.state {
            CachePhase::Active { .. } => {
                for key in withdraws {
                    view.rows.remove(&key);
                }
                view.rows.extend(upserts);
                Ok(())
            }
            CachePhase::Empty => Err(ProjectionCacheError::LeaseExpired),
            CachePhase::Revoked => Err(ProjectionCacheError::Revoked),
        }
    }

    pub(super) fn expire_now(&self) {
        let mut view = self.state.view.lock().unwrap();
        view.rows.clear();
        view.state = CachePhase::Empty;
        self.state.changed.notify_one();
    }

    /// End the subscription's disclosure and erase its cached rows immediately.
    pub fn revoke(&self) {
        let mut view = self.state.view.lock().unwrap();
        view.rows.clear();
        view.state = CachePhase::Revoked;
        self.state.changed.notify_one();
    }

    pub async fn close(mut self) {
        self.revoke();
        let _ = (&mut self.expiry).await;
    }
}

impl<Key> Drop for ProjectionCache<Key> {
    fn drop(&mut self) {
        self.expiry.abort();
        self.state
            .view
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .rows
            .clear();
    }
}

impl<Key> CacheView<Key> {
    fn expire_if_due(&mut self, now: Instant) {
        if matches!(self.state, CachePhase::Active { expires_at } if now >= expires_at) {
            self.rows.clear();
            self.state = CachePhase::Empty;
        }
    }
}

async fn expire<Key>(cache: Arc<CacheState<Key>>) {
    loop {
        let wake = {
            let mut view = cache.view.lock().unwrap();
            view.expire_if_due(Instant::now());
            match view.state {
                CachePhase::Empty => None,
                CachePhase::Active { expires_at } => Some(expires_at),
                CachePhase::Revoked => return,
            }
        };
        if let Some(wake) = wake {
            tokio::select! {
                _ = sleep_until(wake) => {}
                _ = cache.changed.notified() => {}
            }
        } else {
            cache.changed.notified().await;
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProjectionCacheError {
    Entropy,
    Lease(ProjectionLeaseError),
    LeaseExpired,
    OutOfOrderLease,
    Revoked,
}
