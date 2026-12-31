//! A process-local key provider over operator-supplied master keys.

use std::collections::BTreeMap;
use std::sync::RwLock;

use zeroize::Zeroizing;

use super::master_key::WRAP_ENTROPY;
use super::{CipherSuite, DataKey, KeyProvider, KeyVersion, KmsScope, MasterKey};
use crate::Error;

/// Wraps data keys under versioned master keys the operator supplies (again
/// on every reopen): symmetric keys, or X-Wing hybrid post-quantum key pairs
/// (see [`MasterKey`]). Older versions stay readable until retired; the
/// active version wraps new keys. Payloads seal with the provider's
/// [`CipherSuite`], XChaCha20-Poly1305 unless chosen otherwise.
///
/// This is the one place the operating system's random generator is read.
pub struct LocalKmsProvider {
    versions: RwLock<Versions>,
    suite: CipherSuite,
}

struct Versions {
    active: KeyVersion,
    keys: BTreeMap<KeyVersion, Option<MasterKey>>,
}

impl LocalKmsProvider {
    /// OS entropy for a new local key before a provider has a master key.
    pub fn random_bytes(out: &mut [u8]) -> Result<(), Error> {
        getrandom::fill(out).map_err(|_| Error::RandomnessUnavailable)
    }

    /// A provider whose version 1 is `master`.
    pub fn from_master_key(master: impl Into<MasterKey>) -> Self {
        let active = KeyVersion::new(1);
        let keys = BTreeMap::from([(active, Some(master.into()))]);
        Self {
            versions: RwLock::new(Versions { active, keys }),
            suite: CipherSuite::default(),
        }
    }

    /// Seals new payloads with `suite`; envelopes already sealed keep theirs.
    #[must_use]
    pub fn with_payload_suite(self, suite: CipherSuite) -> Self {
        Self { suite, ..self }
    }

    /// Installs a newer version as active; older keys stay readable.
    pub fn activate_version(
        &self,
        version: KeyVersion,
        master: impl Into<MasterKey>,
    ) -> Result<(), Error> {
        self.activate(version, master.into())
    }

    fn activate(&self, version: KeyVersion, master: MasterKey) -> Result<(), Error> {
        let mut state = self.versions.write().map_err(|_| Error::KeyUnavailable)?;
        if version <= state.active {
            return Err(Error::KeyScopeDenied);
        }
        state.keys.insert(version, Some(master));
        state.active = version;
        Ok(())
    }

    /// Retires an inactive version; idempotent.
    pub fn retire_version(&self, version: KeyVersion) -> Result<(), Error> {
        let mut state = self.versions.write().map_err(|_| Error::KeyUnavailable)?;
        if version == state.active {
            return Err(Error::KeyScopeDenied);
        }
        *state.keys.get_mut(&version).ok_or(Error::KeyUnavailable)? = None;
        Ok(())
    }

    /// The encapsulation key a hybrid `version` shares with seal-only
    /// providers ([`MasterKey::seal_only`]); `None` for a symmetric version.
    pub fn encapsulation_key(&self, version: KeyVersion) -> Result<Option<Vec<u8>>, Error> {
        self.with_master(version, |master| Ok(master.encapsulation_key()))
    }

    fn with_master<R>(
        &self,
        version: KeyVersion,
        use_master: impl FnOnce(&MasterKey) -> Result<R, Error>,
    ) -> Result<R, Error> {
        let state = self.versions.read().map_err(|_| Error::KeyUnavailable)?;
        let master = state
            .keys
            .get(&version)
            .ok_or(Error::KeyUnavailable)?
            .as_ref()
            .ok_or(Error::KeyVersionRetired)?;
        use_master(master)
    }
}

impl KeyProvider for LocalKmsProvider {
    fn active_version(&self, _: &KmsScope) -> Result<KeyVersion, Error> {
        Ok(self
            .versions
            .read()
            .map_err(|_| Error::KeyUnavailable)?
            .active)
    }

    fn payload_suite(&self, _: &KmsScope) -> Result<CipherSuite, Error> {
        Ok(self.suite)
    }

    fn wrap_key(
        &self,
        scope: &KmsScope,
        version: KeyVersion,
        key: &DataKey,
    ) -> Result<Vec<u8>, Error> {
        let mut entropy = Zeroizing::new([0; WRAP_ENTROPY]);
        self.fill_random(entropy.as_mut())?;
        self.with_master(version, |master| master.wrap(scope, version, key, &entropy))
    }

    fn unwrap_key(
        &self,
        scope: &KmsScope,
        version: KeyVersion,
        wrapped: &[u8],
    ) -> Result<DataKey, Error> {
        self.with_master(version, |master| master.unwrap(scope, version, wrapped))
    }

    fn fill_random(&self, out: &mut [u8]) -> Result<(), Error> {
        Self::random_bytes(out)
    }
}
