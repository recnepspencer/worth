//! Field-bound secret custody: XChaCha20-Poly1305 or AES-256-GCM envelopes
//! over data keys wrapped symmetrically or by X-Wing hybrid post-quantum key
//! encapsulation, salted commitments that survive key rotation, and a
//! summary that is all an ordinary read discloses.

mod cipher_suite;
mod custody;
mod envelope;
mod key_provider;
mod local_provider;
mod master_key;

pub use cipher_suite::CipherSuite;
pub use custody::{
    reveal_secret, rotate_secret, seal_secret, PreparedSeal, RevealedSecret, SecretBinding,
    SecretInput,
};
pub use envelope::{SecretDigest, SecretEnvelope, SecretField, SecretSummary};
pub use key_provider::{DataKey, KeyProvider, KeyVersion, KmsScope};
pub use local_provider::LocalKmsProvider;
pub use master_key::MasterKey;
