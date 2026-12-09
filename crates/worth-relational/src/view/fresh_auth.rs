//! Step-up decisions: an action that needs a fresh authentication on top of
//! the audience's rights, decided through `worth-authz` against the head's
//! facts, with single-use proofs checked against the nonces this home has
//! already spent.

use worth_authz::{
    AuthChallengePolicy, Authorizer, DenialReason, FreshAuthDecision, FreshAuthProof, IntentDigest,
    Rights, RowRef,
};
use worth_id::{EntityId, SchemaAspectId, TableId};

use super::ReadView;
use crate::constraints::Facts;
use crate::rows::{RowKey, Scope, SystemCluster};
use crate::Error;

/// The home row recording that `principal` spent fresh-auth `nonce`.
pub(crate) fn nonce_key(principal: EntityId, nonce: u64) -> RowKey {
    RowKey::system(
        Scope::Home,
        SystemCluster::SpentNonces,
        principal,
        SchemaAspectId::new(0),
    )
    .with_item(EntityId::new(TableId::new(0), nonce, 0))
}

/// What a step-up demands: the challenge policy and the intent the proof
/// must be bound to.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug)]
pub struct StepUp<'a> {
    pub policy: &'a AuthChallengePolicy,
    pub intent: IntentDigest,
    pub needed: Rights,
}

impl ReadView {
    /// Whether the audience may act on `entity` with `step.needed` given
    /// `proof`: it needs those rights at the head, then a proof from the
    /// same principal, bound to `step.intent`, covering the row, fresh by
    /// the policy and, under a single-use policy, not yet spent here. An
    /// allowed decision carries the nonce to spend with
    /// [`Tx::spend_fresh_auth`](crate::Tx::spend_fresh_auth).
    pub fn step_up(
        &self,
        entity: EntityId,
        step: StepUp<'_>,
        proof: Option<&FreshAuthProof>,
    ) -> Result<FreshAuthDecision, Error> {
        // Absent and withheld deny alike, so the answer says nothing of
        // whether the entity exists.
        let Some(placement) = self.placement(entity)? else {
            return Ok(FreshAuthDecision::Denied(DenialReason::NotGranted));
        };
        let facts = Facts::new(&self.root.home_rows, &self.head.snapshot.rows);
        let principal = self.audience.principal();
        let spent = |nonce| {
            // An unreadable ledger row counts as spent: fail closed.
            self.root
                .home_rows
                .get(&nonce_key(principal, nonce))
                .map_or(true, |row| row.is_some())
        };
        let decided = Authorizer::new(&facts, self.schema.policy())
            .access(self.audience)
            .and_then(|access| {
                step.policy.decide(
                    &access,
                    RowRef::new(entity, placement.scope),
                    step.needed,
                    step.intent,
                    proof,
                    spent,
                )
            });
        facts.settle()?;
        Ok(decided?)
    }
}
