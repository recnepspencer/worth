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
/// to retired. The [`IdentityHome`](crate::IdentityHome) owns the ring: it
/// stores every change before making it here, and reopens the ring from
/// the sealed keys it keeps.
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
    pub(crate) fn new(active: HybridSigningKey) -> Self {
        let public = active.verifying_key().clone();
        Self(Arc::new(RwLock::new(Keys {
            verifying: BTreeMap::from([(public.key_id(), Arc::new(public))]),
            active: Arc::new(active),
            retired: BTreeSet::new(),
        })))
    }

    /// Signs with `next` from now on. The key it replaces keeps verifying
    /// until it is retired.
    pub(crate) fn rotate(&self, next: HybridSigningKey) -> Result<KeyId, Error> {
        let mut keys = self.write();
        keys.admit(next.verifying_key().clone())?;
        let replaced = std::mem::replace(&mut keys.active, Arc::new(next));
        Ok(replaced.key_id())
    }

    /// Trusts a key to verify without ever signing: one this ring's owner
    /// rotated out before reopening it.
    pub(crate) fn admit_retiring(&self, key: HybridVerifyingKey) -> Result<(), Error> {
        self.write().admit(key)
    }

    /// Records a key retired before the ring was reopened, so it never
    /// returns.
    pub(crate) fn tombstone(&self, id: KeyId) {
        self.write().retired.insert(id);
    }

    /// Ends a retiring key's trust for good, so its tokens are refused from
    /// the next request on. Retiring it again changes nothing.
    pub(crate) fn retire(&self, id: KeyId) -> Result<(), Error> {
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

    /// Key `id` as it would verify with a separate classical key allowed
    /// to sign for it; see [`HybridVerifyingKey::with_interop`]. An Ed25519
    /// interop key must not be the Ed25519 half of any key the ring
    /// trusts, or a classical signature would pass as half of a hybrid one.
    pub(crate) fn with_interop(
        &self,
        id: KeyId,
        alg: InteropAlg,
        public_key: &[u8],
    ) -> Result<HybridVerifyingKey, Error> {
        let keys = self.read();
        let Some(key) = keys.verifying.get(&id) else {
            return Err(keys.refusal(id));
        };
        let aliased = |key: &Arc<HybridVerifyingKey>| key.ed25519() == public_key;
        if alg == InteropAlg::EdDsa && keys.verifying.values().any(aliased) {
            return Err(Error::InteropKeyReused);
        }
        HybridVerifyingKey::clone(key).with_interop(alg, public_key)
    }

    /// Replaces a trusted key by itself with its interop keys, as
    /// [`with_interop`](Self::with_interop) made it.
    pub(crate) fn allow_interop(&self, key: HybridVerifyingKey) -> Result<(), Error> {
        let mut keys = self.write();
        let id = key.key_id();
        let Some(slot) = keys.verifying.get_mut(&id) else {
            return Err(keys.refusal(id));
        };
        *slot = Arc::new(key);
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

    /// Every key trusted to verify: the active one and the retiring ones.
    pub(crate) fn trusted(&self) -> Vec<Arc<HybridVerifyingKey>> {
        self.read().verifying.values().cloned().collect()
    }

    /// Every key that verifies now: what an App Home pins in its
    /// [`FederatedRevocationCache`](crate::FederatedRevocationCache).
    pub fn verifying_keys(&self) -> Vec<HybridVerifyingKey> {
        self.read()
            .verifying
            .values()
            .map(|key| (**key).clone())
            .collect()
    }

    /// Every key this ring retired.
    pub(crate) fn retired(&self) -> Vec<KeyId> {
        self.read().retired.iter().copied().collect()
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
