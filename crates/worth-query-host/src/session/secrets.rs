//! Secret fields: sealed by an action under the caller's key custody as
//! the plaintext type the field declares
//! ([`Draft::seal`](crate::Draft::seal)), revealed as that same type only with
//! a fresh step-up proof from the home's trusted issuer — the proof is
//! spent, durably, before anything is decrypted, so a raced or replayed
//! proof never opens a plaintext — and rotated to a new key version
//! without exposing the plaintext to the host.

use worth_authz::{Ability, FreshAuthDecision, FreshAuthProof, IntentDigest, Rights};
use worth_id::{Derivation, Domain, EntityId};
use worth_query_decl::{Declares, EntityRef, FieldRef, FieldType, WorthEntity};
use worth_relational::{RevealRequest, StepUp};
use worth_value::{KeyProvider, KmsScope, RevealedSecret};

use super::Session;
use crate::lifecycle::FrontDoorOp;

use crate::write::secret_binding;
use crate::Error;

/// The session's secret plane.
pub struct SessionSecrets<'s, P> {
    session: &'s Session<P>,
}

/// The intent a step-up proof must be issued for to reveal `field` of
/// `id`.
pub fn reveal_intent<E: WorthEntity, F: FieldType, const I: u16>(
    id: EntityRef<E>,
    field: FieldRef<E, F, I>,
) -> IntentDigest {
    IntentDigest::new(
        Derivation::new(Domain::Reveal)
            .fixed(&id.id().to_le_bytes())
            .u64(worth_id::usize_to_u64(field.index()))
            .finish(),
    )
}

/// The secret cell a reveal targets, resolved from its typed handles.
struct Cell {
    entity: EntityId,
    aspect_name: &'static str,
    field: usize,
    field_name: &'static str,
    intent: IntentDigest,
}

impl<'s, P> SessionSecrets<'s, P> {
    pub(super) fn new(session: &'s Session<P>) -> Self {
        Self { session }
    }

    /// Reveals secret `field` of `id` as its declared plaintext type, with
    /// a fresh `proof` issued for [`reveal_intent`]. A row the principal
    /// may not see, a field it may not reveal and a missing or spent proof
    /// refuse alike.
    pub fn reveal<E: WorthEntity, S: crate::SecretSlot, const I: u16>(
        &self,
        id: EntityRef<E>,
        field: FieldRef<E, S, I>,
        proof: &FreshAuthProof,
        keys: &dyn KeyProvider,
        kms: &KmsScope,
    ) -> Result<RevealedSecret<S::Plain>, Error>
    where
        P: Declares<E>,
    {
        secret_binding(&self.session.core, id, field.index(), kms)?;
        let cell = Cell {
            entity: id.id(),
            aspect_name: E::ROW_NAME,
            field: field.index(),
            field_name: field.name(),
            intent: reveal_intent(id, field),
        };
        let (request, deadline) = self.spend_for(&cell, proof, kms)?;
        let view = self.session.pin()?.pinned().view()?;
        let answer = view.reveal_field(&request, keys);
        if !self.session.core.rel.can_release(&[&view], deadline)? {
            return Err(Error::ReleaseUnavailable);
        }
        Ok(answer?)
    }

    /// Admits the step-up for `cell` and spends its proof in a durable
    /// commit, answering what to reveal once it is spent.
    fn spend_for<'k>(
        &self,
        cell: &Cell,
        proof: &FreshAuthProof,
        kms: &'k KmsScope,
    ) -> Result<(RevealRequest<'k>, Option<worth_value::Timestamp>), Error> {
        let core = &self.session.core;
        core.admit(FrontDoorOp::Secrets)?;
        let refused = Error::StepUpRequired(cell.entity);
        let policy = core.config.fresh_auth.as_ref().ok_or(refused)?;
        let snapshot = self.session.pin()?;
        core.require_live(snapshot.pinned().branch())?;
        let step = StepUp {
            policy,
            intent: cell.intent,
            needed: Rights::of(&[Ability::Reveal]),
        };
        let decided = snapshot
            .pinned()
            .view()?
            .step_up(cell.entity, step, Some(proof))?;
        let FreshAuthDecision::Allowed(admission) = decided else {
            return Err(Error::StepUpRequired(cell.entity));
        };
        // A reusable action challenge cannot authorize plaintext release.
        if admission.spends().is_none() {
            return Err(Error::StepUpRequired(cell.entity));
        }
        let mut tx = core.open_home_tx(FrontDoorOp::Secrets)?;
        let spent = tx
            .spend_fresh_auth(self.session.principal(), cell.intent, admission)
            .and_then(|()| core.rel.commit(tx).into_result());
        match spent {
            Ok(_) => {}
            // A spent proof, or a race to spend it, refuses like a missing
            // one: it opens nothing.
            Err(
                worth_relational::Error::Authz(worth_authz::Error::FreshAuthRefused { .. })
                | worth_relational::Error::Conflict(_),
            ) => return Err(Error::StepUpRequired(cell.entity)),
            Err(other) => return Err(other.into()),
        }
        let (aspect, position) = core.lowered.field_cell(cell.entity.table(), cell.field)?;
        let deadline = admission.deadline(self.session.principal(), cell.intent)?;
        Ok((
            RevealRequest {
                entity: cell.entity,
                aspect,
                field: position,
                aspect_name: cell.aspect_name,
                field_name: cell.field_name,
                kms,
            },
            deadline,
        ))
    }
}
