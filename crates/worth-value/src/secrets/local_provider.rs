//! A process-local key provider over operator-supplied master keys.

use std::collections::BTreeMap;
use std::sync::RwLock;

use chacha20poly1305::{aead::AeadInPlace, KeyInit, Tag, XChaCha20Poly1305};
use zeroize::Zeroizing;

use super::{DataKey, KeyProvider, KeyVersion, KmsScope};
use crate::Error;

/// Wraps data keys with XChaCha20-Poly1305 under versioned master keys the
/// operator supplies (again on every reopen). Older versions stay readable
/// until retired; the active version wraps new keys.
///
/// This is the one place the operating system's random generator is read.
pub struct LocalKmsProvider(RwLock<Versions>);

struct Versions {
    active: KeyVersion,
    keys: BTreeMap<KeyVersion, Option<DataKey>>,
}

impl LocalKmsProvider {
    pub fn from_master_key(master: [u8; 32]) -> Self {
        let active = KeyVersion::new(1);
        let keys = BTreeMap::from([(active, Some(DataKey::from_bytes(master)))]);
        Self(RwLock::new(Versions { active, keys }))
    }

    /// Installs a newer version as active; older keys stay readable.
    pub fn activate_version(&self, version: KeyVersion, master: [u8; 32]) -> Result<(), Error> {
        let mut state = self.0.write().map_err(|_| Error::KeyUnavailable)?;
        if version <= state.active {
            return Err(Error::KeyScopeDenied);
        }
        state
            .keys
            .insert(version, Some(DataKey::from_bytes(master)));
        state.active = version;
        Ok(())
    }

    /// Retires an inactive version; idempotent.
    pub fn retire_version(&self, version: KeyVersion) -> Result<(), Error> {
        let mut state = self.0.write().map_err(|_| Error::KeyUnavailable)?;
        if version == state.active {
            return Err(Error::KeyScopeDenied);
        }
        *state.keys.get_mut(&version).ok_or(Error::KeyUnavailable)? = None;
        Ok(())
    }

    fn with_cipher<R>(
        &self,
        version: KeyVersion,
        use_cipher: impl FnOnce(XChaCha20Poly1305) -> Result<R, Error>,
    ) -> Result<R, Error> {
        let state = self.0.read().map_err(|_| Error::KeyUnavailable)?;
        let key = state
            .keys
            .get(&version)
            .ok_or(Error::KeyUnavailable)?
            .as_ref()
            .ok_or(Error::KeyVersionRetired)?;
        use_cipher(XChaCha20Poly1305::new(key.expose().into()))
    }
}

impl KeyProvider for LocalKmsProvider {
    fn active_version(&self, _: &KmsScope) -> Result<KeyVersion, Error> {
        Ok(self.0.read().map_err(|_| Error::KeyUnavailable)?.active)
    }

    fn wrap_key(
        &self,
        scope: &KmsScope,
        version: KeyVersion,
        key: &DataKey,
    ) -> Result<Vec<u8>, Error> {
        let mut nonce = [0; 24];
        self.fill_random(&mut nonce)?;
        self.with_cipher(version, |cipher| {
            let mut body = Zeroizing::new(*key.expose());
            let tag = cipher
                .encrypt_in_place_detached(
                    (&nonce).into(),
                    &wrap_data(scope, version),
                    body.as_mut(),
                )
                .map_err(|_| Error::KeyUnavailable)?;
            Ok([nonce.as_slice(), body.as_slice(), tag.as_slice()].concat())
        })
    }

    fn unwrap_key(
        &self,
        scope: &KmsScope,
        version: KeyVersion,
        wrapped: &[u8],
    ) -> Result<DataKey, Error> {
        let (nonce, rest) = wrapped
            .split_first_chunk::<24>()
            .ok_or(Error::SecretTampered)?;
        let (encrypted, tag) = rest.split_last_chunk::<16>().ok_or(Error::SecretTampered)?;
        let mut key =
            Zeroizing::new(<[u8; 32]>::try_from(encrypted).map_err(|_| Error::SecretTampered)?);
        self.with_cipher(version, |cipher| {
            cipher
                .decrypt_in_place_detached(
                    nonce.into(),
                    &wrap_data(scope, version),
                    key.as_mut(),
                    Tag::from_slice(tag),
                )
                .map_err(|_| Error::SecretTampered)?;
            Ok(DataKey::from_bytes(*key))
        })
    }

    fn fill_random(&self, out: &mut [u8]) -> Result<(), Error> {
        getrandom::fill(out).map_err(|_| Error::RandomnessUnavailable)
    }
}

fn wrap_data(scope: &KmsScope, version: KeyVersion) -> Vec<u8> {
    let mut data = b"worth.secret.dek-wrap.v1\0".to_vec();
    data.extend_from_slice(&version.get().to_le_bytes());
    data.extend_from_slice(scope.as_str().as_bytes());
    data
}
