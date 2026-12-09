//! The sealed record of one fresh authentication.

use std::collections::BTreeSet;

use worth_id::{BranchId, EntityId};
use worth_value::Timestamp;

use super::FreshAuthRefusal;
use crate::facts::{GrantTarget, RowRef};
use crate::Error;

/// The digest of what a step-up authorizes: the action and its arguments,
/// canonically encoded by whoever issues the challenge.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct IntentDigest([u8; 32]);

impl IntentDigest {
    pub const fn new(digest: [u8; 32]) -> Self {
        Self(digest)
    }

    pub const fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

/// The environment's authenticator: it observes fresh authentications.
///
/// It is the only way to issue a [`FreshAuthProof`]. The proof's fields are
/// private and its one constructor, [`FreshAuthProof::issue`], first has the
/// authenticator verify the presented credential and name the event, so no
/// caller mints a proof for a principal nobody authenticated, or chooses
/// the nonce a single-use policy retires.
pub trait FreshAuthenticator {
    /// What a principal presents to authenticate afresh: a signed
    /// assertion, a one-time code.
    type Credential: ?Sized;

    /// The nonce of the authentication event `credential` proves for
    /// `principal` at `at`, unique per event, or `None` when it proves none.
    fn authenticate(
        &self,
        principal: EntityId,
        credential: &Self::Credential,
        at: Timestamp,
    ) -> Option<u64>;
}

/// Proof that `principal` authenticated afresh at `issued_at` for one
/// intent, over the subjects it covers. Sealed at issuance: only a
/// [`FreshAuthenticator`] issues it, nothing about it changes afterwards,
/// and it is not `Clone`. Admitting it only borrows it; under a single-use
/// policy it is retired when the caller records the nonce its admission
/// [`spends`](super::FreshAuthAdmission::spends), after which the policy
/// refuses it as already spent. This crate only decides whether it
/// satisfies a challenge.
#[derive(Debug, Eq, PartialEq)]
pub struct FreshAuthProof {
    principal: EntityId,
    intent: IntentDigest,
    coverage: BTreeSet<GrantTarget>,
    issued_at: Timestamp,
    nonce: u64,
}

impl FreshAuthProof {
    /// The proof that `credential` authenticates `principal` afresh at `at`
    /// for `intent`, over `coverage`, once `authenticator` verifies it and
    /// names the event's nonce. Refuses with
    /// [`FreshAuthRefusal::NotAuthenticated`] when it does not.
    pub fn issue<A: FreshAuthenticator + ?Sized>(
        authenticator: &A,
        credential: &A::Credential,
        principal: EntityId,
        intent: IntentDigest,
        coverage: impl IntoIterator<Item = GrantTarget>,
        at: Timestamp,
    ) -> Result<Self, Error> {
        let nonce = authenticator
            .authenticate(principal, credential, at)
            .ok_or(Error::FreshAuthRefused {
                refusal: FreshAuthRefusal::NotAuthenticated,
            })?;
        Ok(Self {
            principal,
            intent,
            coverage: coverage.into_iter().collect(),
            issued_at: at,
            nonce,
        })
    }

    pub fn principal(&self) -> EntityId {
        self.principal
    }

    pub fn intent(&self) -> IntentDigest {
        self.intent
    }

    /// The subjects the authentication covers, ascending.
    pub fn coverage(&self) -> impl Iterator<Item = GrantTarget> + '_ {
        self.coverage.iter().copied()
    }

    pub fn issued_at(&self) -> Timestamp {
        self.issued_at
    }

    pub fn nonce(&self) -> u64 {
        self.nonce
    }

    /// Whether the proof names `subject` itself.
    pub fn covers(&self, subject: GrantTarget) -> bool {
        self.coverage.contains(&subject)
    }

    /// Whether the proof covers `row` read on `branch`: its entity, its
    /// scope or the branch.
    pub(crate) fn covers_row(&self, row: RowRef, branch: BranchId) -> bool {
        [
            GrantTarget::Entity(row.entity()),
            GrantTarget::Scope(row.scope()),
            GrantTarget::Branch(branch),
        ]
        .into_iter()
        .any(|subject| self.covers(subject))
    }
}
