//! Access tokens signed by ML-DSA-65 and Ed25519 together, and their
//! admission to a [`worth_http`] front door.
//!
//! A token is admitted only when both signatures verify, so it stays sound
//! while either algorithm does. Signing seeds exist outside this crate only
//! sealed, under a [`KeyProvider`](worth_query_host::KeyProvider).
//!
//! ```
//! use worth_query_host::{EntityId, HomeId, KmsScope, LocalKmsProvider, TableId, Timestamp};
//! use worth_sso::{
//!     HybridKeyRing, HybridSigningKey, RevocationView, SsoAuthenticator, TokenClaims, TokenPolicy,
//!     WorthTokenCodec,
//! };
//! # use worth_value::{MasterKey, SecretBinding};
//! # let kms = LocalKmsProvider::from_master_key(MasterKey::hybrid([7; 32]));
//! # let (home, entity) = (HomeId::from_bytes([1; 16]), EntityId::new(TableId::new(1), 1, 1));
//! let scope = KmsScope::new("worth.sso.signing")?;
//! let binding = SecretBinding { home, entity, aspect: "signing_key", field: "seeds", scope: &scope };
//! let (key, sealed) = HybridSigningKey::create(&kms, binding)?;
//! assert_eq!(HybridSigningKey::open(&kms, binding, &sealed)?.key_id(), key.key_id());
//!
//! let ring = HybridKeyRing::new(key);
//! let credentials =
//!     SsoAuthenticator::new(ring.verifier(TokenPolicy::HybridPqOnly), RevocationView::default());
//! let claims = TokenClaims {
//!     principal_key: b"user-7".as_slice().into(),
//!     purpose: None,
//!     session_id: [4; 16],
//!     expires_at: Timestamp::from_unix_micros(1_000),
//! };
//! let token = WorthTokenCodec::default().encode(&ring, &claims)?;
//! # let mut headers = http::HeaderMap::new();
//! # headers.insert("authorization", format!("Bearer {token}").parse().unwrap());
//! # assert!(credentials.verify(&headers, Timestamp::from_unix_micros(999)).is_ok());
//! # Ok::<(), worth_sso::Error>(())
//! ```
#![forbid(unsafe_code)]

mod authenticator;
mod claims;
mod codec;
mod error;
mod framing;
mod key_id;
mod keys;
mod policy;
mod revocation;
mod ring;

pub use authenticator::SsoAuthenticator;
pub use claims::TokenClaims;
pub use codec::{TokenVerifier, WorthTokenCodec};
pub use error::Error;
pub use framing::UnverifiedToken;
pub use key_id::KeyId;
pub use keys::{HybridSigningKey, HybridVerifyingKey};
pub use policy::{InteropAlg, TokenPolicy};
pub use revocation::RevocationView;
pub use ring::{HybridKeyRing, KeyState};
