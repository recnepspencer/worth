//! Two operation key types issued under the same real principal context.
use super::*;
use std::marker::PhantomData;
use worth_query_decl::facade::application_operation::ApplicationEditStageIdentity;
use worth_query_host::facade::WorthQueryAutoIdempotencyKey;

#[derive(Serialize)]
pub struct TicketKey(pub u64);
impl WorthQueryAutoIdempotencyKey for TicketKey {
    fn derive_auto_key(seed: [u8; 32], probe: u64) -> Self {
        Self(u64::derive_auto_key(seed, probe))
    }
}

#[derive(Serialize)]
pub struct NoteKey([u8; 32]);
impl From<ApplicationEditStageIdentity> for NoteKey {
    fn from(stage: ApplicationEditStageIdentity) -> Self {
        Self(*stage.identity())
    }
}

pub struct EditContext<Key>(PhantomData<Key>);
impl<Key: Serialize + 'static> ApplicationBindingContext<DeskSchema> for EditContext<Key> {
    type PrincipalBinding = <Desktop as ApplicationBindingContext<DeskSchema>>::PrincipalBinding;
    type Mapping = <Desktop as ApplicationBindingContext<DeskSchema>>::Mapping;
    type Principal = <Desktop as ApplicationBindingContext<DeskSchema>>::Principal;
    type PrincipalIdentity = <Desktop as ApplicationBindingContext<DeskSchema>>::PrincipalIdentity;
    type PrincipalIdentityBinding =
        <Desktop as ApplicationBindingContext<DeskSchema>>::PrincipalIdentityBinding;
    type IdempotencyKey = Key;
    type DenialBinding = <Desktop as ApplicationBindingContext<DeskSchema>>::DenialBinding;

    const IDEMPOTENCY_IDENTITY: &'static str =
        <Desktop as ApplicationBindingContext<DeskSchema>>::IDEMPOTENCY_IDENTITY;

    fn principal_binding() -> ApplicationPrincipalBindingRef<
        DeskSchema,
        Self::PrincipalBinding,
        Self::Mapping,
        Self::Principal,
        Self::PrincipalIdentity,
        Self::PrincipalIdentityBinding,
    > {
        Desktop::principal_binding()
    }
}
