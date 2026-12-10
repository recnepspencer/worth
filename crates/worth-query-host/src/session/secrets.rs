//! Secret fields: sealed on write under the caller's key custody as the
//! plaintext type the field declares, revealed as that same type only with
//! a fresh step-up proof from the home's trusted issuer — the proof is
//! spent, durably, before anything is decrypted, so a raced or replayed
//! proof never opens a plaintext — and rotated to a new key version
//! without exposing the plaintext to the host.

use worth_authz::{Ability, FieldPolicy, FreshAuthDecision, FreshAuthProof, IntentDigest, Rights};
use worth_id::{Derivation, Domain, EntityId};
use worth_query_decl::{Declares, EntityRef, FieldRef, FieldType, WorthEntity};
use worth_relational::{RevealRequest, StepUp, MAIN};
use worth_value::{
    rotate_secret, seal_secret, KeyProvider, KeyVersion, KmsScope, RevealedSecret, SecretBinding,
    SecretField, SecretInput, Value, WorthBinaryValue,
};
use zeroize::Zeroize;

use super::Session;
use crate::lifecycle::FrontDoorOp;
use crate::read::ReadAccess;
use crate::Error;

/// A declared secret field type and the plaintext it seals.
// v2-guard: law-trait
pub trait SecretSlot: FieldType {
    type Plain: WorthBinaryValue + Zeroize;
}

impl<T: FieldType + WorthBinaryValue + Zeroize> SecretSlot for SecretField<T> {
    type Plain = T;
}

impl<T: FieldType + WorthBinaryValue + Zeroize> SecretSlot for Option<SecretField<T>> {
    type Plain = T;
}

/// The session's secret plane.
pub struct SessionSecrets<'s, P> {
    session: &'s Session<P>,
}

/// The intent a step-up proof must be issued for to reveal `field` of
/// `id`.
pub fn reveal_intent<E: WorthEntity, F: FieldType>(
    id: EntityRef<E>,
    field: FieldRef<E, F>,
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

    fn binding<'a, E: WorthEntity>(
        &self,
        id: EntityRef<E>,
        field: usize,
        kms: &'a KmsScope,
    ) -> Result<SecretBinding<'a>, Error> {
        let Some(decl) = E::FIELDS.get(field) else {
            return Err(Error::unsupported(
                E::NAME,
                "a secret is sealed, revealed or rotated in a declared field",
            ));
        };
        if decl.shape().policy() != FieldPolicy::Secret {
            return Err(Error::unsupported(
                decl.name(),
                "only a field declared secret is sealed, revealed or rotated",
            ));
        }
        Ok(SecretBinding {
            home: self.session.core.config.home,
            entity: id.id(),
            aspect: E::NAME,
            field: decl.name(),
            scope: kms,
        })
    }

    /// Seals `value` into secret `field` of `id` under the caller's key
    /// custody and commits it.
    pub fn seal<E: WorthEntity, S: SecretSlot>(
        &self,
        id: EntityRef<E>,
        field: FieldRef<E, S>,
        value: &S::Plain,
        keys: &dyn KeyProvider,
        kms: &KmsScope,
    ) -> Result<(), Error>
    where
        P: Declares<E>,
    {
        let index = field.index();
        let input = SecretInput::new(value)?;
        let envelope = seal_secret(keys, self.binding(id, index, kms)?, &input)?;
        let sealed = Value::Secret(envelope);
        self.session
            .batch()?
            .run(|write| write.put_slot::<E>(id.id(), index, sealed.clone()))?;
        Ok(())
    }

    /// Reveals secret `field` of `id` as its declared plaintext type, with
    /// a fresh `proof` issued for [`reveal_intent`]. A row the principal
    /// may not see, a field it may not reveal and a missing or spent proof
    /// refuse alike.
    pub fn reveal<E: WorthEntity, S: SecretSlot>(
        &self,
        id: EntityRef<E>,
        field: FieldRef<E, S>,
        proof: &FreshAuthProof,
        keys: &dyn KeyProvider,
        kms: &KmsScope,
    ) -> Result<RevealedSecret<S::Plain>, Error>
    where
        P: Declares<E>,
    {
        self.binding(id, field.index(), kms)?;
        let cell = Cell {
            entity: id.id(),
            aspect_name: E::NAME,
            field: field.index(),
            field_name: field.name(),
            intent: reveal_intent(id, field),
        };
        let request = self.spend_for(&cell, proof, kms)?;
        Ok(self
            .session
            .pin()?
            .pinned()
            .view()?
            .reveal_field(&request, keys)?)
    }

    /// Admits the step-up for `cell` and spends its proof in a durable
    /// commit, answering what to reveal once it is spent.
    fn spend_for<'k>(
        &self,
        cell: &Cell,
        proof: &FreshAuthProof,
        kms: &'k KmsScope,
    ) -> Result<RevealRequest<'k>, Error> {
        let core = &self.session.core;
        core.admit(FrontDoorOp::Secrets)?;
        let refused = Error::StepUpRequired(cell.entity);
        let policy = core.config.fresh_auth.as_ref().ok_or(refused)?;
        let snapshot = self.session.pin()?;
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
        let mut tx = core.rel.begin(MAIN, None)?;
        let spent = tx
            .spend_fresh_auth(self.session.principal(), admission)
            .and_then(|()| core.rel.commit(tx, None).into_result());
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
        Ok(RevealRequest {
            entity: cell.entity,
            aspect,
            field: position,
            aspect_name: cell.aspect_name,
            field_name: cell.field_name,
            kms,
        })
    }

    /// Re-wraps secret `field` of `id` under key `version`; `false` when
    /// it already was.
    pub fn rotate<E: WorthEntity, S: SecretSlot>(
        &self,
        id: EntityRef<E>,
        field: FieldRef<E, S>,
        keys: &dyn KeyProvider,
        kms: &KmsScope,
        version: KeyVersion,
    ) -> Result<bool, Error>
    where
        P: Declares<E>,
    {
        let binding = self.binding(id, field.index(), kms)?;
        let index = field.index();
        let (rotated, _) = self.session.batch()?.run(|write| {
            let Some(Value::Secret(envelope)) = write.stored_slot::<E>(id.id(), index)? else {
                return Err(Error::NotFound(id.id()));
            };
            match rotate_secret(keys, binding, &envelope, version)? {
                Some(rotated) => write
                    .put_slot::<E>(id.id(), index, Value::Secret(rotated))
                    .map(|()| true),
                None => Ok(false),
            }
        })?;
        Ok(rotated)
    }
}
