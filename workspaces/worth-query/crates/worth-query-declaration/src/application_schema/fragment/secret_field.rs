use std::marker::PhantomData;

use worth_foundational::facade::{
    AspectValue, ScalarAspectType, SecretEnvelopeV1, SecretField, SecretFieldSummary,
};

use crate::application_schema::{
    ApplicationAbilityRef, ApplicationReadableScalarValueBinding, ApplicationScalarValueBinding,
    ApplicationValueDecodeAvailable, ApplicationValueDecodeDenial, ApplicationValueEncodeDenial,
    ApplicationValueIsNotIdentity, ApplicationValueSignedAggregateUnavailable,
    ApplicationValueValidationDenial,
};

use super::{BindingSet, Entity, Scalar};

/// Schema-owned key scope and independent disclosure ability for a field.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SecretFieldDeclaration {
    pub kms_scope: &'static str,
    pub read_secret_ability: &'static str,
    pub ability_scope: &'static str,
}

impl SecretFieldDeclaration {
    #[doc(hidden)]
    pub fn for_entity<E: Entity, S, A>(
        kms_scope: &'static str,
        ability: ApplicationAbilityRef<S, A, E>,
    ) -> Self {
        Self {
            kms_scope,
            read_secret_ability: ability.name(),
            ability_scope: ability.scope(),
        }
    }
}

/// A record member that can carry a secret summary.
#[doc(hidden)]
pub trait SecretFieldProjection: private::Sealed {}
impl<T> SecretFieldProjection for SecretField<T> {}
impl<T> SecretFieldProjection for Option<SecretField<T>> {}

mod private {
    use super::SecretField;

    pub trait Sealed {}
    impl<T> Sealed for SecretField<T> {}
    impl<T> Sealed for Option<SecretField<T>> {}
}

/// Ordinary scalar decoding reduces an envelope to its public summary.
#[doc(hidden)]
pub struct SecretFieldValueBinding<T>(PhantomData<fn() -> T>);

impl<Set: BindingSet, T: 'static> Scalar<SecretField<T>> for Set {
    type Binding = SecretFieldValueBinding<T>;
}

impl<T: 'static> ApplicationScalarValueBinding for SecretFieldValueBinding<T> {
    type Value = SecretField<T>;
    type Unit = ();
    type Decode = ApplicationValueDecodeAvailable;
    type Identity = ApplicationValueIsNotIdentity;
    type SignedAggregate = ApplicationValueSignedAggregateUnavailable;

    const IDENTITY_NAME: &'static str = "worth.secret.field.v1";
    const SCALAR_FAMILY: ScalarAspectType = ScalarAspectType::InlineBytes;
    const SECRET_FIELD: bool = true;

    fn validate(_: &Self::Value) -> Result<(), ApplicationValueValidationDenial> {
        Ok(())
    }

    fn encode(_: &Self::Value) -> Result<AspectValue, ApplicationValueEncodeDenial> {
        Err(ApplicationValueEncodeDenial::CodecRejected {
            binding_identity: Self::IDENTITY,
            reason: "use a secret field write with SecretInput",
        })
    }
}

impl<T: 'static> ApplicationReadableScalarValueBinding for SecretFieldValueBinding<T> {
    fn decode(value: &AspectValue) -> Result<Self::Value, ApplicationValueDecodeDenial> {
        summary(value).map(SecretField::from_summary).ok_or(
            ApplicationValueDecodeDenial::CodecRejected {
                binding_identity: Self::IDENTITY,
            },
        )
    }
}

fn summary(value: &AspectValue) -> Option<SecretFieldSummary> {
    let AspectValue::InlineBytes(bytes) = value else {
        return None;
    };
    Some(SecretEnvelopeV1::decode(bytes).ok()?.summary().clone())
}
