//! Whether a fresh-authentication proof satisfies a challenge at an instant.

use worth_id::EntityId;
use worth_value::Timestamp;

use super::issuer::IssuerId;
use super::{FreshAuthIssuer, FreshAuthProof, IntentDigest};
use crate::facts::{GrantTarget, Rights, RowRef};
use crate::rebac::{Access, Decision, DenialReason};
use crate::Error;

/// What a step-up is demanded for: who acts, for which intent, on which
/// subject.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct AuthChallenge {
    principal: EntityId,
    intent: IntentDigest,
    subject: GrantTarget,
}

impl AuthChallenge {
    pub const fn new(principal: EntityId, intent: IntentDigest, subject: GrantTarget) -> Self {
        Self {
            principal,
            intent,
            subject,
        }
    }
}

/// Why a proof is not issued, or does not satisfy a challenge.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum FreshAuthRefusal {
    /// The authenticator did not verify the presented credential for the
    /// request; no proof is issued.
    NotAuthenticated,
    /// The proof was minted by an issuer the policy does not trust, or the
    /// policy trusts none yet.
    UntrustedIssuer,
    /// Another principal authenticated.
    WrongPrincipal,
    /// The authentication was for another intent.
    WrongIntent,
    /// The authentication does not cover the challenged subject.
    SubjectNotCovered,
    /// The authentication is older than the policy's maximum age.
    Stale,
    /// The proof claims an instant after the one decided; it fails closed.
    IssuedInFuture,
    /// The policy is single-use and the proof's nonce was already spent.
    AlreadySpent,
    /// The answer needs a proof spent by the caller's own commit, and this
    /// one was not.
    NotSpent,
}

impl From<FreshAuthRefusal> for Error {
    fn from(refusal: FreshAuthRefusal) -> Self {
        Self::FreshAuthRefused { refusal }
    }
}

/// A proof admitted for one challenge. When the policy is single-use the
/// caller records [`spends`](Self::spends) atomically with the action it
/// authorizes, so the proof cannot be admitted again.
#[must_use = "a single-use admission's nonce must be retired with the action it authorizes"]
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct FreshAuthAdmission {
    principal: EntityId,
    intent: IntentDigest,
    invalid_at: i128,
    spends: Option<u64>,
}

impl FreshAuthAdmission {
    /// The first microsecond outside the inclusive maximum age. None means
    /// the first invalid instant is beyond the Timestamp domain.
    pub fn deadline(
        &self,
        principal: EntityId,
        intent: IntentDigest,
    ) -> Result<Option<Timestamp>, Error> {
        if principal != self.principal {
            return Err(FreshAuthRefusal::WrongPrincipal.into());
        }
        if intent != self.intent {
            return Err(FreshAuthRefusal::WrongIntent.into());
        }
        Ok(i64::try_from(self.invalid_at)
            .ok()
            .map(Timestamp::from_unix_micros))
    }

    /// The nonce to retire, when the policy is single-use.
    pub fn spends(&self) -> Option<u64> {
        self.spends
    }
}

/// A step-up decision. `Allowed` carries the admission, so a caller of a
/// single-use policy cannot lose the nonce it must retire.
#[must_use = "an allowed step-up carries a nonce to retire under a single-use policy"]
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum FreshAuthDecision {
    /// The baseline rights hold and the proof satisfies the challenge.
    Allowed(FreshAuthAdmission),
    /// Denied, for the existence-blind reason given.
    Denied(DenialReason),
}

/// How fresh, and how reusable, a re-authentication must be, and which
/// issuer's proofs count. A declared policy trusts no issuer and refuses
/// every proof until the installation binds it to its issuer with
/// [`trusting`](Self::trusting). Time is an explicit input: nothing here
/// reads a clock.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct AuthChallengePolicy {
    max_age_micros: u64,
    single_use: bool,
    trusted: Option<IssuerId>,
}

impl AuthChallengePolicy {
    /// Proofs at most `max_age_micros` old at the instant decided, reusable
    /// until then.
    pub const fn new(max_age_micros: u64) -> Self {
        Self {
            max_age_micros,
            single_use: false,
            trusted: None,
        }
    }

    /// The same policy, admitting only proofs `issuer` minted.
    #[must_use]
    pub const fn trusting<A>(mut self, issuer: &FreshAuthIssuer<A>) -> Self {
        self.trusted = Some(issuer.id());
        self
    }

    /// Whether the policy trusts an issuer: one that trusts none refuses
    /// every proof, so an installation that leaves it so has not bound it.
    #[must_use]
    pub const fn is_bound(&self) -> bool {
        self.trusted.is_some()
    }

    /// Each proof satisfies one challenge only.
    #[must_use]
    pub const fn single_use(mut self) -> Self {
        self.single_use = true;
        self
    }

    /// Admits `proof` for `challenge` at `at`, refusing a proof from an
    /// issuer the policy does not trust, one bound to another principal,
    /// intent or subject, a stale or future one, and,
    /// under a single-use policy, one whose nonce `spent` reports retired.
    pub fn admit(
        &self,
        proof: &FreshAuthProof,
        challenge: &AuthChallenge,
        at: Timestamp,
        spent: impl Fn(u64) -> bool,
    ) -> Result<FreshAuthAdmission, Error> {
        let covered = proof.covers(challenge.subject);
        let binding = Binding {
            principal: challenge.principal,
            intent: challenge.intent,
            covered,
            at,
        };
        self.check(proof, binding, spent(proof.nonce()))
            .map_err(Error::from)
    }

    /// Whether `access`'s audience may use `needed` on `row` with the step-up
    /// `proof` for `intent`. The baseline decision comes first and is
    /// returned as it is when it denies, so an audience without the
    /// baseline rights hears [`DenialReason::NotGranted`], never whether a
    /// proof or the row's coverage would have mattered. Otherwise a proof
    /// that does not cover the row denies with
    /// [`DenialReason::ScopeMismatch`], and a missing or otherwise
    /// unsatisfying one with [`DenialReason::FreshAuthRequired`]. Under a
    /// single-use policy the caller retires the nonce the
    /// [`FreshAuthDecision::Allowed`] admission [`spends`](FreshAuthAdmission::spends)
    /// atomically with the action it authorizes; until then the proof stays
    /// admissible.
    pub fn decide(
        &self,
        access: &Access<'_>,
        row: RowRef,
        needed: Rights,
        intent: IntentDigest,
        proof: Option<&FreshAuthProof>,
        spent: impl Fn(u64) -> bool,
    ) -> Result<FreshAuthDecision, Error> {
        let baseline = access.decide(row, needed)?;
        let (Decision::Allowed, Some(proof)) = (baseline, proof) else {
            return Ok(FreshAuthDecision::Denied(match baseline {
                Decision::Allowed => DenialReason::FreshAuthRequired,
                Decision::Denied(reason) => reason,
            }));
        };
        let audience = access.audience();
        let binding = Binding {
            principal: audience.principal(),
            intent,
            covered: proof.covers_row(row, audience.branch()),
            at: audience.at(),
        };
        Ok(match self.check(proof, binding, spent(proof.nonce())) {
            Ok(admission) => FreshAuthDecision::Allowed(admission),
            Err(FreshAuthRefusal::SubjectNotCovered) => {
                FreshAuthDecision::Denied(DenialReason::ScopeMismatch)
            }
            Err(_) => FreshAuthDecision::Denied(DenialReason::FreshAuthRequired),
        })
    }

    /// Checks the proof's issuer, then its bindings, then its age, then its
    /// use.
    fn check(
        &self,
        proof: &FreshAuthProof,
        binding: Binding,
        spent: bool,
    ) -> Result<FreshAuthAdmission, FreshAuthRefusal> {
        let age =
            i128::from(binding.at.unix_micros()) - i128::from(proof.issued_at().unix_micros());
        if self.trusted != Some(proof.issuer()) {
            Err(FreshAuthRefusal::UntrustedIssuer)
        } else if proof.principal() != binding.principal {
            Err(FreshAuthRefusal::WrongPrincipal)
        } else if proof.intent() != binding.intent {
            Err(FreshAuthRefusal::WrongIntent)
        } else if !binding.covered {
            Err(FreshAuthRefusal::SubjectNotCovered)
        } else if age < 0 {
            Err(FreshAuthRefusal::IssuedInFuture)
        } else if age > i128::from(self.max_age_micros) {
            Err(FreshAuthRefusal::Stale)
        } else if self.single_use && spent {
            Err(FreshAuthRefusal::AlreadySpent)
        } else {
            let spends = self.single_use.then_some(proof.nonce());
            Ok(FreshAuthAdmission {
                principal: binding.principal,
                intent: binding.intent,
                invalid_at: i128::from(proof.issued_at().unix_micros())
                    + i128::from(self.max_age_micros)
                    + 1,
                spends,
            })
        }
    }
}

/// What a proof is checked against: the acting principal, the intent,
/// whether the proof covers the subject, and the instant.
#[derive(Clone, Copy)]
struct Binding {
    principal: EntityId,
    intent: IntentDigest,
    covered: bool,
    at: Timestamp,
}
