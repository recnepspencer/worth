//! The sealed record of one fresh authentication.

use std::collections::BTreeSet;

use worth_id::{derive, BranchId, Domain, EntityId};
use worth_value::Timestamp;

use super::issuer::IssuerId;
use super::FreshAuthIssuer;
use crate::facts::{GrantTarget, RowRef};

/// The digest of what a step-up authorizes: the action and its arguments,
/// canonically encoded by whoever issues the challenge.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct IntentDigest([u8; 32]);

impl IntentDigest {
    pub const fn new(digest: [u8; 32]) -> Self {
        Self(digest)
    }

    /// What a step-up to reveal sealed `field` of `entity`'s `aspect` is
    /// issued for, by the names the field was sealed under.
    pub fn of_reveal(entity: EntityId, aspect: &str, field: &str) -> Self {
        Self(derive(
            Domain::Reveal,
            &[&entity.to_le_bytes(), aspect.as_bytes(), field.as_bytes()],
        ))
    }

    pub const fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

/// Proof that `principal` authenticated afresh at `issued_at` for one
/// intent, over the subjects it covers, as one [`FreshAuthIssuer`]'s
/// authenticator verified and observed it. Sealed at issuance: its fields
/// are private, only an issuer mints it, it carries that issuer's identity,
/// nothing about it changes afterwards, and it is not `Clone`. A challenge
/// policy admits it only when it trusts that issuer. Admitting it only
/// borrows it; under a single-use policy it is retired when the caller
/// records the nonce its admission
/// [`spends`](super::FreshAuthAdmission::spends), after which the policy
/// refuses it as already spent.
#[derive(Debug, Eq, PartialEq)]
pub struct FreshAuthProof {
    issuer: IssuerId,
    principal: EntityId,
    intent: IntentDigest,
    coverage: BTreeSet<GrantTarget>,
    issued_at: Timestamp,
    nonce: u64,
}

impl FreshAuthProof {
    /// The proof an issuer mints for the event its authenticator observed.
    pub(super) fn issued(
        issuer: IssuerId,
        principal: EntityId,
        intent: IntentDigest,
        coverage: Vec<GrantTarget>,
        issued_at: Timestamp,
        nonce: u64,
    ) -> Self {
        Self {
            issuer,
            principal,
            intent,
            coverage: coverage.into_iter().collect(),
            issued_at,
            nonce,
        }
    }

    /// Whether `issuer` minted this proof.
    pub fn issued_by<A>(&self, issuer: &FreshAuthIssuer<A>) -> bool {
        self.issuer == issuer.id()
    }

    pub(crate) fn issuer(&self) -> IssuerId {
        self.issuer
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
    pub(super) fn covers_row(&self, row: RowRef, branch: BranchId) -> bool {
        [
            GrantTarget::Entity(row.entity()),
            GrantTarget::Scope(row.scope()),
            GrantTarget::Branch(branch),
        ]
        .into_iter()
        .any(|subject| self.covers(subject))
    }
}
