use std::{collections::BTreeMap, sync::RwLock};

use chacha20poly1305::{aead::AeadInPlace, KeyInit, Tag, XChaCha20Poly1305};
use zeroize::Zeroizing;

use super::{KeyManagementProvider, KeyVersion, KmsError, KmsScopeName, ZeroizingDek};

/// A process-local provider for installations that supply their own key
/// material. The operator supplies retained versions again on reopen.
pub struct LocalSealedKmsProvider(RwLock<Versions>);

struct Versions {
    active: KeyVersion,
    keys: BTreeMap<KeyVersion, Option<ZeroizingDek>>,
}

impl LocalSealedKmsProvider {
    pub fn from_master_key(master: [u8; 32]) -> Self {
        let active = KeyVersion::new(1);
        let keys = BTreeMap::from([(active, Some(ZeroizingDek::from_bytes(master)))]);
        Self(RwLock::new(Versions { active, keys }))
    }

    /// Installs a fresh version as active and retains older keys for reads.
    pub fn activate_version(&self, version: KeyVersion, master: [u8; 32]) -> Result<(), KmsError> {
        let key = ZeroizingDek::from_bytes(master);
        let mut state = self.0.write().map_err(|_| KmsError::Unavailable)?;
        if version <= state.active {
            return Err(KmsError::ScopeDenied);
        }
        state.keys.insert(version, Some(key));
        state.active = version;
        Ok(())
    }

    /// Retires an inactive key version. Calls are idempotent.
    pub fn retire_version(&self, version: KeyVersion) -> Result<(), KmsError> {
        let mut state = self.0.write().map_err(|_| KmsError::Unavailable)?;
        if version == state.active {
            return Err(KmsError::ScopeDenied);
        }
        *state.keys.get_mut(&version).ok_or(KmsError::Unavailable)? = None;
        Ok(())
    }

    fn use_key<R>(
        &self,
        version: KeyVersion,
        use_cipher: impl FnOnce(XChaCha20Poly1305) -> Result<R, KmsError>,
    ) -> Result<R, KmsError> {
        let state = self.0.read().map_err(|_| KmsError::Unavailable)?;
        let key = state
            .keys
            .get(&version)
            .ok_or(KmsError::Unavailable)?
            .as_ref()
            .ok_or(KmsError::KeyVersionRetired)?;
        use_cipher(XChaCha20Poly1305::new(key.expose().into()))
    }
}

impl KeyManagementProvider for LocalSealedKmsProvider {
    fn active_key_version(&self, _: &KmsScopeName) -> Result<KeyVersion, KmsError> {
        Ok(self.0.read().map_err(|_| KmsError::Unavailable)?.active)
    }

    fn wrap_dek(
        &self,
        scope: &KmsScopeName,
        version: KeyVersion,
        dek: &ZeroizingDek,
    ) -> Result<Vec<u8>, KmsError> {
        self.use_key(version, |cipher| {
            let mut nonce = [0; 24];
            getrandom::fill(&mut nonce).map_err(|_| KmsError::Unavailable)?;
            let mut body = Zeroizing::new(*dek.expose());
            let tag = cipher
                .encrypt_in_place_detached(
                    (&nonce).into(),
                    &associated_data(scope, version),
                    body.as_mut(),
                )
                .map_err(|_| KmsError::Unavailable)?;
            Ok([nonce.as_slice(), body.as_slice(), tag.as_slice()].concat())
        })
    }

    fn unwrap_dek(
        &self,
        scope: &KmsScopeName,
        version: KeyVersion,
        wrapped_dek: &[u8],
    ) -> Result<ZeroizingDek, KmsError> {
        let (nonce, rest) = wrapped_dek
            .split_first_chunk::<24>()
            .ok_or(KmsError::InvalidWrappedKey)?;
        let (encrypted, tag) = rest
            .split_last_chunk::<16>()
            .ok_or(KmsError::InvalidWrappedKey)?;
        let mut key = Zeroizing::new(
            <[u8; 32]>::try_from(encrypted).map_err(|_| KmsError::InvalidWrappedKey)?,
        );
        self.use_key(version, |cipher| {
            cipher
                .decrypt_in_place_detached(
                    nonce.into(),
                    &associated_data(scope, version),
                    key.as_mut(),
                    Tag::from_slice(tag),
                )
                .map_err(|_| KmsError::InvalidWrappedKey)?;
            Ok(ZeroizingDek::from_bytes(*key))
        })
    }
}

fn associated_data(scope: &KmsScopeName, version: KeyVersion) -> Vec<u8> {
    let mut data = b"worth.secret.dek-wrap.v1\0".to_vec();
    data.extend_from_slice(&version.get().to_le_bytes());
    data.extend_from_slice(scope.as_str().as_bytes());
    data
}
