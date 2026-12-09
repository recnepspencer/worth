//! Who issues fresh-authentication proofs: the environment's authenticator,
//! verifying a credential for one exact request, behind an issuer whose
//! identity every proof carries and a challenge policy trusts.

use std::sync::atomic::{AtomicU64, Ordering};

use worth_id::EntityId;
use worth_value::Timestamp;

use super::{FreshAuthProof, FreshAuthRefusal, IntentDigest};
use crate::facts::GrantTarget;
use crate::Error;

/// What a credential must prove: that `principal` authenticated afresh for
/// `intent`, over `coverage`.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FreshAuthRequest<'a> {
    pub principal: EntityId,
    pub intent: IntentDigest,
    /// The subjects the proof will cover, ascending and distinct.
    pub coverage: &'a [GrantTarget],
}

/// One authentication event as the authenticator observed it: its nonce,
/// unique per event, and the instant it happened.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct AuthenticatedEvent {
    nonce: u64,
    issued_at: Timestamp,
}

impl AuthenticatedEvent {
    pub const fn new(nonce: u64, issued_at: Timestamp) -> Self {
        Self { nonce, issued_at }
    }
}

/// The environment's authenticator: it observes fresh authentications.
///
/// It sees the whole request a proof will carry (principal, intent and
/// coverage) and names the event, so a credential verified for one intent
/// or subject never yields a proof for another, and the proof's nonce and
/// instant are the authenticator's, not its caller's.
pub trait FreshAuthenticator {
    /// What a principal presents to authenticate afresh: a signed
    /// assertion, a one-time code.
    type Credential: ?Sized;

    /// The event `credential` proves for `request`, or `None` when it
    /// proves none.
    fn authenticate(
        &self,
        request: FreshAuthRequest<'_>,
        credential: &Self::Credential,
    ) -> Option<AuthenticatedEvent>;
}

/// The identity of one [`FreshAuthIssuer`]: unique in the process and never
/// reused, so no other issuer, however its authenticator is written, can
/// mint a proof carrying it.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) struct IssuerId(u64);

/// The only way to mint a [`FreshAuthProof`]: an installed authenticator
/// behind an identity that every proof it issues carries. A challenge
/// policy admits only proofs from the issuer it
/// [trusts](super::AuthChallengePolicy::trusting), so a proof minted by any
/// other issuer is refused as [`FreshAuthRefusal::UntrustedIssuer`].
#[derive(Debug)]
pub struct FreshAuthIssuer<A> {
    authenticator: A,
    id: IssuerId,
}

impl<A: FreshAuthenticator> FreshAuthIssuer<A> {
    /// An issuer with a fresh identity, verifying through `authenticator`.
    pub fn new(authenticator: A) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        Self {
            authenticator,
            id: IssuerId(NEXT.fetch_add(1, Ordering::Relaxed)),
        }
    }

    /// The proof that `credential` authenticates `principal` afresh for
    /// `intent` over `coverage`, at the instant and under the nonce the
    /// authenticator observed. Refuses with
    /// [`FreshAuthRefusal::NotAuthenticated`] when the authenticator does
    /// not verify it for exactly that request.
    pub fn issue(
        &self,
        credential: &A::Credential,
        principal: EntityId,
        intent: IntentDigest,
        coverage: impl IntoIterator<Item = GrantTarget>,
    ) -> Result<FreshAuthProof, Error> {
        let mut coverage: Vec<GrantTarget> = coverage.into_iter().collect();
        coverage.sort_unstable();
        coverage.dedup();
        let request = FreshAuthRequest {
            principal,
            intent,
            coverage: &coverage,
        };
        let event = self.authenticator.authenticate(request, credential).ok_or(
            Error::FreshAuthRefused {
                refusal: FreshAuthRefusal::NotAuthenticated,
            },
        )?;
        Ok(FreshAuthProof::issued(
            self.id,
            principal,
            intent,
            coverage,
            event.issued_at,
            event.nonce,
        ))
    }
}

impl<A> FreshAuthIssuer<A> {
    pub(crate) const fn id(&self) -> IssuerId {
        self.id
    }
}
