//! Field-bound secret custody: XChaCha20-Poly1305 envelopes over wrapped
//! data keys, salted commitments that survive key rotation, and a summary
//! that is all an ordinary read discloses.

mod custody;
mod envelope;
mod key_provider;
mod local_provider;

pub use custody::{
    reveal_secret, rotate_secret, seal_secret, PreparedSeal, RevealedSecret, SecretBinding,
    SecretInput,
};
pub use envelope::{SecretDigest, SecretEnvelope, SecretField, SecretSummary};
pub use key_provider::{DataKey, KeyProvider, KeyVersion, KmsScope};
pub use local_provider::LocalKmsProvider;
