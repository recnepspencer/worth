use zeroize::Zeroizing;

use crate::facade::InlineBytes;

use super::custody::encode_envelope;
use super::secret_value::random_salt;
use super::{
    KeyManagementProvider, KeyVersion, KmsScopeName, SecretCustodyDenial, SecretDigest,
    SecretFieldBinding, SecretPlaintext, ZeroizingDek,
};

/// A wrapped key held in memory until the record's native identity is known.
pub struct PreparedSecretSeal {
    scope: KmsScopeName,
    version: KeyVersion,
    dek: ZeroizingDek,
    wrapped: Vec<u8>,
}

impl PreparedSecretSeal {
    /// Completes provider calls before the caller opens a durable mutation.
    pub fn prepare(
        provider: &dyn KeyManagementProvider,
        scope: &KmsScopeName,
    ) -> Result<Self, SecretCustodyDenial> {
        use SecretCustodyDenial::KmsUnavailable;
        let version = provider.active_key_version(scope).map_err(KmsUnavailable)?;
        let dek =
            ZeroizingDek::generate().map_err(|_| SecretCustodyDenial::RandomnessUnavailable)?;
        let wrapped = provider
            .wrap_dek(scope, version, &dek)
            .map_err(KmsUnavailable)?;
        Ok(Self {
            scope: scope.clone(),
            version,
            dek,
            wrapped,
        })
    }

    pub fn retained_bytes(&self) -> usize {
        self.scope
            .retained_bytes()
            .saturating_add(self.wrapped.capacity())
    }

    pub fn scope(&self) -> &KmsScopeName {
        &self.scope
    }

    /// Authenticates the record's final identity without contacting the provider.
    pub fn seal(
        &self,
        binding: SecretFieldBinding<'_>,
        plaintext: &SecretPlaintext,
    ) -> Result<InlineBytes, SecretCustodyDenial> {
        use SecretCustodyDenial::{Capacity, InvalidSecretValue, RandomnessUnavailable};
        if binding.scope != &self.scope {
            return Err(InvalidSecretValue);
        }
        let salt = random_salt().map_err(|_| RandomnessUnavailable)?;
        let digest = SecretDigest::commit(&salt, plaintext.bytes());
        let size = salt
            .len()
            .checked_add(plaintext.bytes().len())
            .ok_or(Capacity)?;
        let mut payload = Zeroizing::new(Vec::new());
        payload.try_reserve_exact(size).map_err(|_| Capacity)?;
        payload.extend_from_slice(salt.as_slice());
        payload.extend_from_slice(plaintext.bytes());
        encode_envelope(
            binding,
            self.version,
            &self.dek,
            &self.wrapped,
            digest,
            &mut payload,
        )
    }
}
