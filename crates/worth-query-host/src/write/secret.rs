//! Secret fields an action writes: sealed under the caller's key custody
//! as the plaintext type the field declares, or re-wrapped under a new key
//! version, in the action's own commit and without exposing the plaintext
//! to the host.

use worth_authz::FieldPolicy;
use worth_query_decl::{
    lowering::WritableField, lowering::WritesField, Declares, Entity, EntityRef, FieldRef,
    FieldType, WorthEntity,
};
use worth_value::{
    rotate_secret, seal_secret, KeyProvider, KeyVersion, KmsScope, SecretBinding, SecretField,
    SecretInput, Value, WorthBinaryValue,
};
use zeroize::Zeroize;

use super::Draft;
use crate::home::Core;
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

/// The binding secret `field` of `id` is sealed under in `core`'s home;
/// refused unless the field is declared secret.
pub(crate) fn secret_binding<'a, E: WorthEntity>(
    core: &Core,
    id: EntityRef<E>,
    field: usize,
    kms: &'a KmsScope,
) -> Result<SecretBinding<'a>, Error> {
    let Some(decl) = E::FIELDS.get(field) else {
        return Err(Error::unsupported(
            E::ROW_NAME,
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
        home: core.config.engine.id(),
        entity: id.id(),
        aspect: E::ROW_NAME,
        field: decl.name(),
        scope: kms,
    })
}

impl<P, A> Draft<'_, P, A> {
    /// Seals `value` into secret `field` of `id` under the caller's key
    /// custody.
    #[inline]
    pub fn seal<E: WorthEntity + WritableField<I>, S: SecretSlot, const I: u16>(
        &mut self,
        id: EntityRef<E>,
        field: FieldRef<E, S, I>,
        value: &S::Plain,
        (keys, kms): (&dyn KeyProvider, &KmsScope),
    ) -> Result<(), Error>
    where
        P: Declares<Entity, E>,
        A: WritesField<E, I>,
    {
        self.inner.seal::<E, S, I>(id, field, value, (keys, kms))
    }

    /// Re-wraps secret `field` of `id` under key `version`; `false` when
    /// it already was.
    #[inline]
    pub fn rotate<E: WorthEntity + WritableField<I>, S: SecretSlot, const I: u16>(
        &mut self,
        id: EntityRef<E>,
        field: FieldRef<E, S, I>,
        (keys, kms): (&dyn KeyProvider, &KmsScope),
        version: KeyVersion,
    ) -> Result<bool, Error>
    where
        P: Declares<Entity, E>,
        A: WritesField<E, I>,
    {
        self.inner
            .rotate::<E, S, I>(id, field, (keys, kms), version)
    }
}

impl crate::write::DraftCore<'_> {
    pub(super) fn seal<E: WorthEntity + WritableField<I>, S: SecretSlot, const I: u16>(
        &mut self,
        id: EntityRef<E>,
        field: FieldRef<E, S, I>,
        value: &S::Plain,
        (keys, kms): (&dyn KeyProvider, &KmsScope),
    ) -> Result<(), Error> {
        self.core.require_live(self.tx.branch())?;
        let binding = secret_binding(self.core, id, field.index(), kms)?;
        let envelope = seal_secret(keys, binding, &SecretInput::new(value)?)?;
        let layout = self.core.lowered.layout(E::ENTITY.table())?;
        let cell = (id.id(), field.index());
        self.field_stage()
            .set_slot(layout, cell, Some(Value::secret(envelope)))
    }

    pub(super) fn rotate<E: WorthEntity + WritableField<I>, S: SecretSlot, const I: u16>(
        &mut self,
        id: EntityRef<E>,
        field: FieldRef<E, S, I>,
        (keys, kms): (&dyn KeyProvider, &KmsScope),
        version: KeyVersion,
    ) -> Result<bool, Error> {
        self.core.require_live(self.tx.branch())?;
        let binding = secret_binding(self.core, id, field.index(), kms)?;
        self.visible(id.id())?;
        let layout = self.core.lowered.layout(E::ENTITY.table())?;
        let (mut slots, _) = self.field_stage().stored_slots(layout, id.id())?;
        let Some(Value::Secret(envelope)) = slots.get_mut(field.index()).and_then(Option::take)
        else {
            return Err(Error::NotFound(id.id()));
        };
        match rotate_secret(keys, binding, &envelope, version)? {
            Some(rotated) => {
                let cell = (id.id(), field.index());
                self.field_stage()
                    .set_slot(layout, cell, Some(Value::secret(rotated)))?;
                Ok(true)
            }
            None => Ok(false),
        }
    }
}
