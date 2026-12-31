//! Access tokens signed by ML-DSA-65 and Ed25519 together, and their
//! admission to a [`worth_http`] front door.
//!
//! A token is admitted only when both signatures verify, so it stays sound
//! while either algorithm does. Signing seeds exist outside this crate only
//! sealed, under a [`KeyProvider`](worth_query_host::KeyProvider).
//!
//! An [`IdentityHome`] keeps the keys and every session family in a
//! WORTH home of its own, so no undo, checkout or restore of an
//! application returns an ended session, a used grant or a retired key.
//!
//! ```
//! use std::{sync::Arc, time::Duration};
//! use worth_query_decl::Timestamp;
//! use worth_query_host::KmsScope;
//! use worth_query_open::LocalKmsProvider;
//! use worth_sso::{Identity, IdentityHome, KeyCustody, SubjectAuth, SubjectId, TokenPolicy};
//! # use worth_query_host::HomeId;
//! # use worth_query_open::{CursorKey, HomeBuilder, HomeConfig, ManualClock, RamDisk, RamMedia};
//! # use worth_value::MasterKey;
//! # let home_id = HomeId::from_bytes([1; 16]);
//! # let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(1_000_000)));
//! # let config = HomeConfig::new(home_id, clock, CursorKey::new([7; 32]));
//! # let master = LocalKmsProvider::from_master_key(MasterKey::hybrid([7; 32]));
//! let custody = KeyCustody { provider: Arc::new(master), scope: KmsScope::new("worth.sso")?, home: home_id };
//! # let (home, _) = HomeBuilder::<Identity>::new(RamMedia::new(&RamDisk::new()), config).provide(custody.clone()).open()?;
//! let idp = IdentityHome::open(home, custody)?;
//! let subject = SubjectId::new([1; 16], [2; 16]);
//! idp.register_subject(subject)?;
//! let (ttl, refresh_ttl) = (Duration::from_secs(300), Duration::from_secs(86_400));
//! let auth = SubjectAuth { subject, purpose: None, audience: "home-a", ttl, refresh_ttl };
//! let issued = idp.issue_session(auth)?;
//! let claims = idp.verifier(TokenPolicy::HybridPqOnly, "home-a")
//!     .verify(&issued.access, Timestamp::from_unix_micros(1_000_001))?;
//! assert_eq!(&*claims.principal_key, &*subject.principal_key());
//! // The token presented once rotates; presenting it again ends the family.
//! let next = idp.rotate_refresh(&issued.refresh, "home-a")?;
//! assert!(idp.rotate_refresh(&issued.refresh, "home-a").is_err());
//! assert!(!idp.is_family_active(next.family_id)?);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
#![forbid(unsafe_code)]

mod assertion;
mod claims;
mod codec;
mod error;
mod federation;
mod framing;
mod grant;
mod http;
mod identity;
mod key_id;
mod keys;
mod oidc;
mod policy;
mod ring;
mod rp;
mod webauthn;
mod wire;
mod workload;

pub use assertion::MAX_ASSERTION_LIFETIME;
pub use claims::{OnBehalfOf, TokenClaims, WorkloadClaims, MAX_ACCESS_TTL};
pub use codec::TokenVerifier;
pub use error::Error;
pub use federation::{
    FederatedRevocationCache, PrincipalCutoff, RevocationDelta, RevocationHealth, RevocationPolicy,
    SignedRevocationDelta, PUBLISH_INTERVAL,
};
pub use framing::UnverifiedToken;
pub use grant::{AuthCode, RecoveryCode, RefreshTokenDigest, RefreshTokenSecret};
pub use http::{mount_scim_routes, BackchannelLogout, SsoConfig, WorthSso, SCIM_AUDIENCE};
pub use identity::{
    step_up_challenge, watermark_page_stream, watermark_stream, Identity, IdentityHome,
    IdentityWorker, IsolatedIdentityHome, IssuedSession, KeyCustody, PasskeyAssertion,
    RestoredIdentity, RevocationView, RevocationWatermark, ScimUserWrite, SsoAuthenticator,
    SsoLifetimePolicy, SsoStepUpAuthenticator, StepUpAssertion, StepUpCredential, SubjectAuth,
    SubjectId, TotpAlg, TotpEnrollment, Watermark, WorkloadToken,
};
pub use key_id::KeyId;
pub use keys::{HybridSigningKey, HybridVerifyingKey};
pub use oidc::OidcClient;
pub use policy::{InteropAlg, TokenPolicy};
pub use ring::{HybridKeyRing, KeyState};
pub use rp::{FederatedSubject, OidcProviderConfig, ProviderRequest};
pub use webauthn::ceremony::RelyingParty;
pub use webauthn::cose::CoseAlg;
pub use workload::{
    CertFingerprint, WorkloadCredential, WorkloadKind, WorkloadRegistration, WorkloadSpec,
};
/// Policy vocabulary for provider key refresh and single-flight deduplication.
pub use worth_http::{Backoff, FlightPolicy, RetryLimit, RetryPolicy};
/// The custody vocabulary [`HybridSigningKey::create`] and
/// [`HybridSigningKey::open`] name: what a key's seeds are sealed to.
pub use worth_value::{MasterKey, SecretBinding, SecretEnvelope};
