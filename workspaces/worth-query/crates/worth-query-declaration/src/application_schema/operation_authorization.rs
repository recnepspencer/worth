//! A typed description of the operation's declared authorization lane.
use super::{ApplicationOperationMarkerIdentity, ApplicationSchema};
use std::marker::PhantomData;

/// The authorization declaration of an operation. Installation still validates
/// the requirements and binds the real principal and policy authorities.
pub trait ApplicationOperationAuthorization<Schema: ApplicationSchema>:
    ApplicationOperationMarkerIdentity<Schema>
{
    type Mode: AuthorizationMode<Schema>;
}

pub trait AuthorizationMode<Schema: ApplicationSchema>: sealed::Sealed {}

/// The operation uses its declared ability requirements.
pub struct RequiresAbilities<Abilities>(PhantomData<fn() -> Abilities>);

impl<Schema: ApplicationSchema, Abilities> AuthorizationMode<Schema>
    for RequiresAbilities<Abilities>
{
}

/// The operation requires a valid authenticated principal in its declared scope.
pub struct PrincipalOnly;

impl<Schema: ApplicationSchema> AuthorizationMode<Schema> for PrincipalOnly {}

mod sealed {
    pub trait Sealed {}
    impl Sealed for super::PrincipalOnly {}
    impl<Abilities> Sealed for super::RequiresAbilities<Abilities> {}
}
