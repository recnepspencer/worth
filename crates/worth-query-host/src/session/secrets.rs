//! Secret fields: sealed on write under the caller's key custody, revealed
//! only with a fresh step-up proof from the home's trusted issuer (spent
//! once when the policy is single-use), and rotated to a new key version
//! without exposing the plaintext to the host.

use worth_authz::{Ability, FieldPolicy, FreshAuthDecision, FreshAuthProof, IntentDigest, Rights};
use worth_id::EntityId;
use worth_query_decl::{EntityRef, FieldRef, FieldType, WorthEntity};
use worth_relational::{RevealRequest, StepUp, MAIN};
use worth_value::{
    rotate_secret, seal_secret, KeyProvider, KeyVersion, KmsScope, RevealedSecret, SecretBinding,
    SecretInput, Value, WorthBinaryValue,
};

use super::Session;
use crate::read::ReadAccess;
use crate::Error;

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
    let mut hash = blake3::Hasher::new_derive_key("worth.host.reveal.v1");
    hash.update(&id.id().to_le_bytes());
    hash.update(&(field.index() as u64).to_le_bytes());
    IntentDigest::new(*hash.finalize().as_bytes())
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
        if E::FIELDS[field].shape().policy() != FieldPolicy::Secret {
            return Err(Error::unsupported(
                E::FIELDS[field].name(),
                "only a field declared secret is sealed, revealed or rotated",
            ));
        }
        Ok(SecretBinding {
            home: self.session.core.config.home,
            entity: id.id(),
            aspect: E::NAME,
            field: field_name::<E>(field),
            scope: kms,
        })
    }

    /// Seals `value` into secret `field` of `id` under the caller's key
    /// custody and commits it.
    pub fn seal<E, F, V>(
        &self,
        id: EntityRef<E>,
        field: FieldRef<E, F>,
        value: &V,
        keys: &dyn KeyProvider,
        kms: &KmsScope,
    ) -> Result<(), Error>
    where
        E: WorthEntity,
        F: FieldType,
        V: WorthBinaryValue,
    {
        let index = field.index();
        let envelope = seal_secret(
            keys,
            self.binding(id, index, kms)?,
            &SecretInput::new(value)?,
        )?;
        let sealed = Value::Secret(envelope);
        self.session
            .batch()?
            .run(|write| write.put_slot::<E>(id.id(), index, sealed.clone()))?;
        Ok(())
    }

    /// Reveals secret `field` of `id` as text, with a fresh `proof` issued
    /// for [`reveal_intent`]. A row the principal may not see, a field it
    /// may not reveal and a missing or spent proof refuse alike.
    pub fn reveal<E: WorthEntity, F: FieldType>(
        &self,
        id: EntityRef<E>,
        field: FieldRef<E, F>,
        proof: &FreshAuthProof,
        keys: &dyn KeyProvider,
        kms: &KmsScope,
    ) -> Result<RevealedSecret<String>, Error> {
        self.binding(id, field.index(), kms)?;
        let cell = Cell {
            entity: id.id(),
            aspect_name: E::NAME,
            field: field.index(),
            field_name: field_name::<E>(field.index()),
            intent: reveal_intent(id, field),
        };
        self.reveal_cell(&cell, proof, keys, kms)
    }

    fn reveal_cell(
        &self,
        cell: &Cell,
        proof: &FreshAuthProof,
        keys: &dyn KeyProvider,
        kms: &KmsScope,
    ) -> Result<RevealedSecret<String>, Error> {
        let core = &self.session.core;
        let refused = Error::StepUpRequired(cell.entity);
        let policy = core.config.fresh_auth.as_ref().ok_or(refused)?;
        let snapshot = self.session.pin()?;
        let view = &snapshot.pinned().view;
        let step = StepUp {
            policy,
            intent: cell.intent,
            needed: Rights::of(&[Ability::Reveal]),
        };
        let FreshAuthDecision::Allowed(admission) = view.step_up(cell.entity, step, Some(proof))?
        else {
            return Err(Error::StepUpRequired(cell.entity));
        };
        let (aspect, position) = core.lowered.field_cell(cell.aspect_name, cell.field)?;
        let request = RevealRequest {
            entity: cell.entity,
            aspect,
            field: position,
            aspect_name: cell.aspect_name,
            field_name: cell.field_name,
            kms,
        };
        let revealed = view.reveal_field(&request, keys)?;
        let mut tx = core.rel.begin(MAIN)?;
        tx.spend_fresh_auth(self.session.principal(), admission)?;
        core.rel.commit(tx).into_result()?;
        Ok(revealed)
    }

    /// Re-wraps secret `field` of `id` under key `version`; `false` when
    /// it already was.
    pub fn rotate<E: WorthEntity, F: FieldType>(
        &self,
        id: EntityRef<E>,
        field: FieldRef<E, F>,
        keys: &dyn KeyProvider,
        kms: &KmsScope,
        version: KeyVersion,
    ) -> Result<bool, Error> {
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

/// The secret cell a reveal targets, resolved from its typed handles.
struct Cell {
    entity: EntityId,
    aspect_name: &'static str,
    field: usize,
    field_name: &'static str,
    intent: IntentDigest,
}

fn field_name<E: WorthEntity>(index: usize) -> &'static str {
    E::FIELDS[index].name()
}
