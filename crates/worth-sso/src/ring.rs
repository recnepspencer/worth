use crate::{
    key_id::KeyId,
    keys::{HybridSigningKey, HybridVerifyingKey},
    Error,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    sync::Arc,
};

/// Where a key stands in its rotation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum KeyState {
    /// Signs new tokens, and verifies.
    Active,
    /// Signs nothing more, and still verifies what it signed.
    Retiring,
    /// Verifies nothing, and never returns to the ring.
    Retired,
}

/// The ring as its owner stores it at one instant: the active key, every
/// key still trusted to verify, and every key retired.
pub(crate) struct Keys {
    pub active: Arc<HybridSigningKey>,
    /// The active key and every retiring one, each with the classical keys
    /// allowed to sign for it.
    pub verifying: BTreeMap<KeyId, Arc<HybridVerifyingKey>>,
    pub retired: BTreeSet<KeyId>,
}

impl Keys {
    fn refusal(&self, id: KeyId) -> Error {
        if self.retired.contains(&id) {
            Error::RetiredKey(id)
        } else {
            Error::UnknownKey(id)
        }
    }

    pub(crate) fn state(&self, id: KeyId) -> Option<KeyState> {
        if self.active.key_id() == id {
            Some(KeyState::Active)
        } else if self.verifying.contains_key(&id) {
            Some(KeyState::Retiring)
        } else {
            self.retired.contains(&id).then_some(KeyState::Retired)
        }
    }

    /// A key trusted to verify now.
    pub(crate) fn verifying(&self, id: KeyId) -> Result<Arc<HybridVerifyingKey>, Error> {
        let key = self.verifying.get(&id).cloned();
        key.ok_or_else(|| self.refusal(id))
    }
}

type Read = dyn Fn() -> Result<Keys, Error> + Send + Sync;

/// One active signing key and the keys still trusted to verify.
///
/// Clones share one ring. Keys move only forward, from active to retiring
/// to retired. The [`IdentityHome`](crate::IdentityHome) owns the ring and
/// changes it only in its records: every answer here reads them afresh,
/// so it never differs from what the home committed, through any handle.
#[derive(Clone)]
pub struct HybridKeyRing(Arc<Read>);

impl HybridKeyRing {
    /// The ring `read` answers from, each time it is asked.
    pub(crate) fn new(read: impl Fn() -> Result<Keys, Error> + Send + Sync + 'static) -> Self {
        Self(Arc::new(read))
    }

    pub(crate) fn keys(&self) -> Result<Keys, Error> {
        (self.0)()
    }

    pub fn active_key(&self) -> Result<KeyId, Error> {
        Ok(self.keys()?.active.key_id())
    }

    /// None for a key this ring never held.
    pub fn state(&self, id: KeyId) -> Result<Option<KeyState>, Error> {
        Ok(self.keys()?.state(id))
    }

    /// The active key, shared so signing happens outside any read.
    pub(crate) fn signer(&self) -> Result<Arc<HybridSigningKey>, Error> {
        Ok(self.keys()?.active)
    }

    /// A key trusted to verify now.
    pub(crate) fn verifying(&self, id: KeyId) -> Result<Arc<HybridVerifyingKey>, Error> {
        self.keys()?.verifying(id)
    }

    /// Every key that verifies now: what an App Home pins in its
    /// [`FederatedRevocationCache`](crate::FederatedRevocationCache).
    pub fn verifying_keys(&self) -> Result<Vec<HybridVerifyingKey>, Error> {
        let keys = self.keys()?;
        Ok(keys.verifying.values().map(|key| (**key).clone()).collect())
    }
}

impl fmt::Debug for HybridKeyRing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HybridKeyRing").finish_non_exhaustive()
    }
}
