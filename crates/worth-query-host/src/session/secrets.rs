//! Secret fields: sealed by an action under the caller's key custody as
//! the plaintext type the field declares
//! ([`Draft::seal`](crate::Draft::seal)), revealed as that same type only with
//! a fresh step-up proof from the home's trusted issuer — the proof is
//! spent, durably, before anything is decrypted, so a raced or replayed
//! proof never opens a plaintext — and rotated to a new key version
//! without exposing the plaintext to the host.

use worth_authz::{Ability, FreshAuthDecision, FreshAuthProof, IntentDigest, Rights};
use worth_home::ReleaseFence;
use worth_id::EntityId;
use worth_query_decl::lowering::{
    Action, Declares, Entity, FieldRef, FieldType, Latest, ProgramScope, Reads, SecretSlot,
    WorthAction, WorthEntity, WritableField, WritesField,
};
use worth_query_decl::{EntityRef, WorthEmptyAction};
use worth_relational::{FreshAuthSpend, ReadView, RevealAuthorization, RevealRequest, StepUp};
use worth_value::{KeyProvider, KeyVersion, KmsScope, RevealedSecret, Timestamp};

use super::Session;

use crate::write::{secret_binding, Repeat};
use crate::Error;

/// The intent a step-up proof must be issued for to reveal `field` of
/// `id`.
pub fn reveal_intent<E: WorthEntity, F: FieldType, const I: u16>(
    id: EntityRef<E>,
    field: FieldRef<E, F, I>,
) -> IntentDigest {
    IntentDigest::of_reveal(id.id(), E::ROW_NAME, field.name())
}

/// The secret cell a reveal targets, resolved from its typed handles.
struct Cell {
    entity: EntityId,
    aspect_name: &'static str,
    field: usize,
    field_name: &'static str,
    intent: IntentDigest,
}

impl<P: ProgramScope> Session<P> {
    /// Seals `value` (`Some`) or rotates (`None`) secret `field` of `id` under
    /// zero-field action `A` without exposing a `Draft` closure. Returns
    /// `Ok(bool)` (`true` when sealed or rotated, `false` on no-op rotation).
    #[inline]
    pub fn write_secret<A, E, S, const I: u16>(
        &self,
        id: EntityRef<E>,
        field: FieldRef<E, S, I>,
        value: Option<&S::Plain>,
        rotate_to: Option<KeyVersion>,
        custody: (&dyn KeyProvider, &KmsScope),
    ) -> Result<bool, Error>
    where
        P: Declares<Entity, E> + Declares<Action, A>,
        A: WorthAction<Basis = Latest> + WorthEmptyAction + WritesField<E, I> + Reads<E>,
        E: WorthEntity + WritableField<I, A>,
        S: SecretSlot,
    {
        let branch = self.branch()?;
        let resources = self.resources_ref()?;
        crate::write::act::<P, A, bool, (bool, Option<worth_home::Receipt>), Error>(
            &self.inner.core,
            resources,
            (branch, self.inner.actor),
            (id.id(), None, None),
            None,
            worth_query_runtime::plan_intent(
                self.program().name(),
                A::ACTION,
                id.id(),
                &[],
                None,
                None,
            ),
            Repeat::Fresh,
            None,
            &mut |draft| match (value, rotate_to) {
                (Some(plain), _) => {
                    draft.seal(id, field, plain, custody)?;
                    Ok(true)
                }
                (None, Some(version)) => {
                    draft.read_field(id, field)?;
                    draft.rotate(id, field, custody, version)
                }
                (None, None) => Err(Error::unsupported(
                    field.name(),
                    "write_secret requires plaintext to seal or a target key version to rotate",
                )),
            },
            None,
        )
        .map(|(made, _)| made)
    }

    /// Reveals secret `field` of `id` as its declared plaintext type, with
    /// a fresh `proof` issued for [`reveal_intent`]. A row the principal
    /// may not see, a field it may not reveal and a missing or spent proof
    /// refuse alike.
    #[inline]
    pub fn reveal<E: WorthEntity, S: SecretSlot, const I: u16>(
        &self,
        id: EntityRef<E>,
        field: FieldRef<E, S, I>,
        proof: &FreshAuthProof,
        keys: &dyn KeyProvider,
        kms: &KmsScope,
    ) -> Result<RevealedSecret<S::Plain>, Error>
    where
        P: Declares<Entity, E>,
    {
        self.inner.reveal(id, field, proof, keys, kms)
    }
}

impl super::SessionCore {
    fn reveal<E: WorthEntity, S: worth_query_decl::lowering::SecretSlot, const I: u16>(
        &self,
        id: EntityRef<E>,
        field: FieldRef<E, S, I>,
        proof: &FreshAuthProof,
        keys: &dyn KeyProvider,
        kms: &KmsScope,
    ) -> Result<RevealedSecret<S::Plain>, Error> {
        secret_binding(&self.core, id, field.index(), kms)?;
        let cell = Cell {
            entity: id.id(),
            aspect_name: E::ROW_NAME,
            field: field.index(),
            field_name: field.name(),
            intent: reveal_intent(id, field),
        };
        let core = &self.core;
        core.require_open()?;
        // The step-up is decided, and its proof spent, through the view
        // taken before the spend; the plaintext is released through the
        // one taken after it, to the proof's deadline.
        let decided = self.pin()?.pinned()?.view()?;
        core.release_after(ReleaseFence::Views(&[&*decided]), None, || {
            let (deadline, spend) = self.spend_for(&decided, &cell, proof)?;
            let view = self.pin()?.pinned()?.view()?;
            core.release_after(ReleaseFence::Views(&[&*view]), deadline, || {
                let authorized = self.authorize(&view, (&cell, kms), spend)?;
                Ok(ReadView::reveal_field(authorized, keys)?)
            })
        })
    }

    /// Leave to reveal `cell` on `view`, which shows its proof spent; one
    /// that went stale since refuses like a missing one.
    fn authorize<'v, 'k>(
        &self,
        view: &'v ReadView,
        (cell, kms): (&Cell, &'k KmsScope),
        spend: FreshAuthSpend,
    ) -> Result<RevealAuthorization<'v, 'k>, Error> {
        let lowered = &self.core.lowered;
        let (aspect, field) = lowered.field_cell(cell.entity.table(), cell.field)?;
        let request = RevealRequest {
            entity: cell.entity,
            aspect,
            field,
            aspect_name: cell.aspect_name,
            field_name: cell.field_name,
            kms,
        };
        view.authorize_reveal(request, spend).map_err(|error| {
            if let worth_relational::Error::Authz(worth_authz::Error::FreshAuthRefused { .. }) =
                error
            {
                worth_query_runtime::error_from_inner(
                    worth_query_runtime::ErrorInner::StepUpRequired(cell.entity),
                )
            } else {
                error.into()
            }
        })
    }

    /// Admits the step-up for `cell` on `view` and spends its proof in a
    /// durable commit, answering when it goes stale and its one spend.
    fn spend_for(
        &self,
        view: &ReadView,
        cell: &Cell,
        proof: &FreshAuthProof,
    ) -> Result<(Option<Timestamp>, FreshAuthSpend), Error> {
        let core = &self.core;
        let refused = worth_query_runtime::error_from_inner(
            worth_query_runtime::ErrorInner::StepUpRequired(cell.entity),
        );
        let policy = core.engine_config().authentication().ok_or(refused)?;
        core.require_live(view.branch())?;
        let step = StepUp {
            policy,
            intent: cell.intent,
            needed: Rights::of(&[Ability::Reveal]),
        };
        let decided = view.step_up(cell.entity, step, Some(proof))?;
        let FreshAuthDecision::Allowed(admission) = decided else {
            return Err(worth_query_runtime::error_from_inner(
                worth_query_runtime::ErrorInner::StepUpRequired(cell.entity),
            ));
        };
        // A reusable action challenge cannot authorize plaintext release.
        if admission.spends().is_none() {
            return Err(worth_query_runtime::error_from_inner(
                worth_query_runtime::ErrorInner::StepUpRequired(cell.entity),
            ));
        }
        let principal = self.principal();
        let deadline = admission
            .deadline(principal, cell.intent)
            .map_err(worth_authz::Error::from)?;
        let mut tx = core.open_home_tx()?;
        let spent = tx
            .spend_fresh_auth(principal, cell.intent, admission)
            .and_then(|spend| core.rel.commit(tx).into_result().map(|_| spend));
        match spent {
            Ok(spend) => Ok((deadline, spend)),
            // A spent proof, or a race to spend it, refuses like a missing
            // one: it opens nothing.
            Err(
                worth_relational::Error::Authz(worth_authz::Error::FreshAuthRefused { .. })
                | worth_relational::Error::Conflict(_),
            ) => Err(worth_query_runtime::error_from_inner(
                worth_query_runtime::ErrorInner::StepUpRequired(cell.entity),
            )),
            Err(other) => Err(other.into()),
        }
    }
}
