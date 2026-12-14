use crate::{
    key_id::KeyId,
    keys::{HybridSigningKey, HybridVerifyingKey},
    policy::InteropAlg,
    Error,
};
use std::{
    collections::{btree_map::Entry, BTreeMap, BTreeSet},
    fmt,
    sync::{Arc, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard},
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

/// One active signing key and the keys still trusted to verify.
///
/// Clones share one ring. Keys move only forward, from active to retiring
/// to retired, and only [`retire`](Self::retire) ends a key's trust. The
/// ring lives in memory: its owner reopens it from sealed envelopes.
#[derive(Clone)]
pub struct HybridKeyRing(Arc<RwLock<Keys>>);

struct Keys {
    active: Arc<HybridSigningKey>,
    /// The active key and every retiring one.
    verifying: BTreeMap<KeyId, Arc<HybridVerifyingKey>>,
    retired: BTreeSet<KeyId>,
}

impl Keys {
    /// Trusts `key` to verify, unless this ring has ever held it.
    fn admit(&mut self, key: HybridVerifyingKey) -> Result<(), Error> {
        let id = key.key_id();
        if self.retired.contains(&id) {
            return Err(Error::KeyAlreadyKnown(id));
        }
        match self.verifying.entry(id) {
            Entry::Occupied(_) => Err(Error::KeyAlreadyKnown(id)),
            Entry::Vacant(slot) => {
                slot.insert(Arc::new(key));
                Ok(())
            }
        }
    }

    fn refusal(&self, id: KeyId) -> Error {
        if self.retired.contains(&id) {
            Error::RetiredKey(id)
        } else {
            Error::UnknownKey(id)
        }
    }
}

impl HybridKeyRing {
    pub fn new(active: HybridSigningKey) -> Self {
        let public = active.verifying_key().clone();
        Self(Arc::new(RwLock::new(Keys {
            verifying: BTreeMap::from([(public.key_id(), Arc::new(public))]),
            active: Arc::new(active),
            retired: BTreeSet::new(),
        })))
    }

    /// Signs with `next` from now on. The key it replaces keeps verifying
    /// until it is retired.
    pub fn rotate(&self, next: HybridSigningKey) -> Result<KeyId, Error> {
        let mut keys = self.write();
        keys.admit(next.verifying_key().clone())?;
        let replaced = std::mem::replace(&mut keys.active, Arc::new(next));
        Ok(replaced.key_id())
    }

    /// Trusts a key to verify without ever signing: one this ring's owner
    /// rotated out before reopening it.
    pub fn admit_retiring(&self, key: HybridVerifyingKey) -> Result<(), Error> {
        self.write().admit(key)
    }

    /// Ends a retiring key's trust for good, so its tokens are refused from
    /// the next request on. Retiring it again changes nothing.
    pub fn retire(&self, id: KeyId) -> Result<(), Error> {
        let mut keys = self.write();
        if keys.active.key_id() == id {
            return Err(Error::ActiveKeyCannotRetire);
        }
        if keys.verifying.remove(&id).is_some() {
            keys.retired.insert(id);
        }
        if keys.retired.contains(&id) {
            Ok(())
        } else {
            Err(Error::UnknownKey(id))
        }
    }

    /// Lets a separate classical key sign for key `id`; see
    /// [`HybridVerifyingKey::with_interop`].
    pub fn allow_interop(
        &self,
        id: KeyId,
        alg: InteropAlg,
        public_key: &[u8],
    ) -> Result<(), Error> {
        let mut keys = self.write();
        let Some(key) = keys.verifying.get_mut(&id) else {
            return Err(keys.refusal(id));
        };
        *key = Arc::new(HybridVerifyingKey::clone(key).with_interop(alg, public_key)?);
        Ok(())
    }

    pub fn active_key(&self) -> KeyId {
        self.read().active.key_id()
    }

    /// None for a key this ring never held.
    pub fn state(&self, id: KeyId) -> Option<KeyState> {
        let keys = self.read();
        if keys.active.key_id() == id {
            Some(KeyState::Active)
        } else if keys.verifying.contains_key(&id) {
            Some(KeyState::Retiring)
        } else {
            keys.retired.contains(&id).then_some(KeyState::Retired)
        }
    }

    /// The active key, shared so signing happens outside the lock.
    pub(crate) fn signer(&self) -> Arc<HybridSigningKey> {
        self.read().active.clone()
    }

    /// A key trusted to verify now, shared so verifying happens outside the
    /// lock.
    pub(crate) fn verifying(&self, id: KeyId) -> Result<Arc<HybridVerifyingKey>, Error> {
        let keys = self.read();
        keys.verifying
            .get(&id)
            .cloned()
            .ok_or_else(|| keys.refusal(id))
    }

    fn read(&self) -> RwLockReadGuard<'_, Keys> {
        self.0.read().unwrap_or_else(PoisonError::into_inner)
    }

    fn write(&self) -> RwLockWriteGuard<'_, Keys> {
        self.0.write().unwrap_or_else(PoisonError::into_inner)
    }
}

impl fmt::Debug for HybridKeyRing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let keys = self.read();
        f.debug_struct("HybridKeyRing")
            .field("active", &keys.active.key_id())
            .field("verifying", &keys.verifying.keys())
            .field("retired", &keys.retired)
            .finish()
    }
}
