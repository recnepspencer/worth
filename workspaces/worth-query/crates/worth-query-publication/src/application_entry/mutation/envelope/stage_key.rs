//! Resolve a typed stage key from caller data or the aggregate's position.
use super::*;

#[derive(Clone, Copy)]
pub struct WorthQuerySharedEditStageKey;

pub struct WorthQueryExplicitEditStageKey<Key>(Arc<Key>);

impl<Key> WorthQueryExplicitEditStageKey<Key> {
    pub fn new(key: Key) -> Self {
        Self(Arc::new(key))
    }
}

#[derive(Clone, Copy)]
pub struct WorthQueryDerivedEditStageKey;

mod sealed {
    pub trait KeyMode {}
    impl KeyMode for super::WorthQuerySharedEditStageKey {}
    impl<Key> KeyMode for super::WorthQueryExplicitEditStageKey<Key> {}
    impl KeyMode for super::WorthQueryDerivedEditStageKey {}
}

pub trait EditStageKey<S, B, Key>: sealed::KeyMode
where
    S: ApplicationSchema,
    B: ApplicationMutationBinding<S>,
{
    #[doc(hidden)]
    fn resolve(
        &self,
        key: &Arc<ApplicationEditEnvelopeKey<Key>>,
        ordinal: usize,
    ) -> Result<Arc<ApplicationEditEnvelopeKey<B::IdempotencyKey>>, ApplicationMutationIdentityDenial>;
}

impl<S, B, Key> EditStageKey<S, B, Key> for WorthQuerySharedEditStageKey
where
    S: ApplicationSchema,
    B: ApplicationMutationBinding<S, IdempotencyKey = Key>,
{
    fn resolve(
        &self,
        key: &Arc<ApplicationEditEnvelopeKey<Key>>,
        _: usize,
    ) -> Result<Arc<ApplicationEditEnvelopeKey<Key>>, ApplicationMutationIdentityDenial> {
        Ok(key.clone())
    }
}

impl<S, B, Key> EditStageKey<S, B, Key> for WorthQueryExplicitEditStageKey<B::IdempotencyKey>
where
    S: ApplicationSchema,
    B: ApplicationMutationBinding<S>,
    Key: serde::Serialize,
{
    fn resolve(
        &self,
        key: &Arc<ApplicationEditEnvelopeKey<Key>>,
        _: usize,
    ) -> Result<Arc<ApplicationEditEnvelopeKey<B::IdempotencyKey>>, ApplicationMutationIdentityDenial>
    {
        key.bind_stage_key::<S, B>(self.0.clone()).map(Arc::new)
    }
}

impl<S, B, Key> EditStageKey<S, B, Key> for WorthQueryDerivedEditStageKey
where
    S: ApplicationSchema,
    B: ApplicationMutationBinding<S>,
    B::IdempotencyKey: From<ApplicationEditStageIdentity>,
    Key: serde::Serialize,
{
    fn resolve(
        &self,
        key: &Arc<ApplicationEditEnvelopeKey<Key>>,
        ordinal: usize,
    ) -> Result<Arc<ApplicationEditEnvelopeKey<B::IdempotencyKey>>, ApplicationMutationIdentityDenial>
    {
        key.derive_stage_key::<S, B>(ordinal).map(Arc::new)
    }
}
