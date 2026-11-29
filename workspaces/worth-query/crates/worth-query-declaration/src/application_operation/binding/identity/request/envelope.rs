//! One real typed envelope key and canonical identities of its authored stages.
use super::*;
use serde::Serialize;
use std::sync::Arc;

/// A framework stage identity describes custody and result position. It is not
/// a domain-typed idempotency key or permission to perform a stage.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ApplicationEditStageIdentity {
    ordinal: usize,
    identity: [u8; 32],
}
impl ApplicationEditStageIdentity {
    pub const fn ordinal(&self) -> usize {
        self.ordinal
    }
    pub const fn identity(&self) -> &[u8; 32] {
        &self.identity
    }
}

/// The aggregate key names the envelope. A stage can retain that typed key,
/// carry its own typed key, or derive one from its canonical position.
pub struct ApplicationEditEnvelopeKey<Key> {
    key: Arc<Key>,
    namespace: String,
    canonical: super::super::ApplicationCanonicalIdentity,
    stage_key: Option<super::super::ApplicationCanonicalIdentity>,
}
impl<Key: Serialize> ApplicationEditEnvelopeKey<Key> {
    pub fn encode(namespace: &str, key: Key) -> Result<Self, ApplicationValueEncodeDenial> {
        let canonical =
            super::super::canonical_identity("worth-query.edit-envelope-key.v1", namespace, &key)
                .map_err(envelope_encoding_denial)?;
        Ok(Self {
            key: Arc::new(key),
            namespace: namespace.to_owned(),
            canonical,
            stage_key: None,
        })
    }

    /// Attaches a typed key to a stage. The aggregate key still owns the sole
    /// durable idempotency record, and the stage key contributes to intent.
    pub fn bind_stage_key<S, B>(
        &self,
        key: Arc<B::IdempotencyKey>,
    ) -> Result<ApplicationEditEnvelopeKey<B::IdempotencyKey>, ApplicationMutationIdentityDenial>
    where
        S: ApplicationSchema,
        B: ApplicationMutationBinding<S>,
    {
        let stage_key = super::super::application_mutation_key_identity::<S, B>(&key)
            .map_err(ApplicationMutationIdentityDenial::Key)?;
        Ok(ApplicationEditEnvelopeKey {
            key,
            namespace: self.namespace.clone(),
            canonical: self.canonical,
            stage_key: Some(stage_key),
        })
    }

    pub fn derive_stage_key<S, B>(
        &self,
        ordinal: usize,
    ) -> Result<ApplicationEditEnvelopeKey<B::IdempotencyKey>, ApplicationMutationIdentityDenial>
    where
        S: ApplicationSchema,
        B: ApplicationMutationBinding<S>,
        B::IdempotencyKey: From<ApplicationEditStageIdentity>,
    {
        let stage = self.stage_canonical(ordinal)?;
        self.bind_stage_key::<S, B>(Arc::new(
            ApplicationEditStageIdentity {
                ordinal,
                identity: stage.identity,
            }
            .into(),
        ))
    }

    pub fn stage_key_identity(&self) -> Option<[u8; 32]> {
        self.stage_key.map(|key| key.identity)
    }

    fn stage_canonical(
        &self,
        ordinal: usize,
    ) -> Result<super::super::ApplicationCanonicalIdentity, ApplicationMutationIdentityDenial> {
        let canonical = if let Some(stage_key) = self.stage_key {
            super::super::canonical_identity(
                "worth-query.edit-keyed-stage.v1",
                &self.namespace,
                &(self.canonical.identity, ordinal, stage_key.identity),
            )
        } else {
            super::super::canonical_identity(
                "worth-query.edit-stage.v1",
                &self.namespace,
                &(self.canonical.identity, ordinal),
            )
        };
        canonical.map_err(|cause| {
            ApplicationMutationIdentityDenial::Key(envelope_encoding_denial(cause))
        })
    }

    fn stage_work(
        &self,
        stage: super::super::ApplicationCanonicalIdentity,
    ) -> ApplicationCanonicalWork {
        self.stage_key
            .map_or(stage.work, |key| stage.work.combine(key.work))
    }

    pub fn key(&self) -> &Key {
        &self.key
    }
    pub const fn identity(&self) -> &[u8; 32] {
        &self.canonical.identity
    }
    pub const fn canonical_work(&self) -> ApplicationCanonicalWork {
        self.canonical.work
    }

    /// Each binding retains the envelope's real key type and value. Only its
    /// actual typed input is encoded here; the envelope key was encoded once.
    pub fn stage<'a, S, B>(
        &'a self,
        input: &'a B::Input,
        ordinal: usize,
    ) -> Result<ApplicationMutationIdentities<'a, S, B>, ApplicationMutationIdentityDenial>
    where
        S: ApplicationSchema,
        B: ApplicationMutationBinding<S, IdempotencyKey = Key>,
    {
        let encoded = input_identity::<B::InputBinding>(input)
            .map_err(ApplicationMutationIdentityDenial::Input)?;
        let stage = self.stage_canonical(ordinal)?;
        Ok(ApplicationMutationIdentities {
            key: &self.key,
            input: MutationInput::Borrowed(input),
            key_identity: self.canonical.identity,
            stage: Some(ApplicationEditStageIdentity {
                ordinal,
                identity: stage.identity,
            }),
            input_identity: encoded.canonical.identity,
            work: encoded.canonical.work.combine(self.stage_work(stage)),
            capture: encoded.capture,
            marker: PhantomData,
        })
    }
}

fn envelope_encoding_denial(cause: CanonicalEncodeError) -> ApplicationValueEncodeDenial {
    use worth_foundational::facade::ValueCodecDenial;

    let binding_identity = crate::portable_identity::WorthQueryPortableTypeIdentity::declared(
        "worth-query.edit-envelope",
    );
    let cause = match cause {
        CanonicalEncodeError::Serialization => return super::super::rejected(binding_identity),
        CanonicalEncodeError::CapacityOverflow => ValueCodecDenial::WireBytes,
        CanonicalEncodeError::Allocation => ValueCodecDenial::Allocation,
        CanonicalEncodeError::AdmissionDeferred => ValueCodecDenial::InternalInconsistency,
        CanonicalEncodeError::Admission(never) => match never {},
    };
    ApplicationValueEncodeDenial::Canonical {
        binding_identity,
        cause,
    }
}

/// Canonical intent of the complete ordered stage list. The input and root
/// names come from the same nominal bindings that execute each stage.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub enum ApplicationEditEnvelopeOrder {
    DeclaredDependencies,
    OrderedAuthored,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ApplicationEditIntentIdentity {
    identity: [u8; 32],
    order: ApplicationEditEnvelopeOrder,
}
impl ApplicationEditIntentIdentity {
    pub const fn identity(&self) -> &[u8; 32] {
        &self.identity
    }
    pub const fn order(&self) -> ApplicationEditEnvelopeOrder {
        self.order
    }
}

/// Descriptive stage intent, with construction tied to an actual typed input.
#[derive(Serialize)]
pub struct ApplicationEditStageIntent {
    binding: &'static str,
    input: [u8; 32],
    discovered_root: bool,
    root: Vec<EditConnectionIntent>,
    #[serde(skip_serializing_if = "Option::is_none")]
    stage_key: Option<[u8; 32]>,
}
#[derive(Serialize)]
struct EditConnectionIntent {
    identity: &'static str,
    source_instance: &'static str,
    source_feature: &'static str,
    source_port: &'static str,
    target_instance: &'static str,
    target_feature: &'static str,
    target_port: &'static str,
    required: bool,
    exports: bool,
    demand_only: bool,
}
impl ApplicationEditStageIntent {
    pub fn new<S, B, R>(input: &ApplicationEncodedInput<B::InputBinding>) -> Self
    where
        S: ApplicationSchema,
        B: ApplicationMutationBinding<S>,
        R: crate::application_program::ApplicationProgramOutputShape<S>,
    {
        let root = R::connections()
            .into_iter()
            .map(|connection| EditConnectionIntent {
                identity: connection.identity(),
                source_instance: connection.source_instance(),
                source_feature: connection.source_feature(),
                source_port: connection.source_port(),
                target_instance: connection.target_instance(),
                target_feature: connection.target_feature(),
                target_port: connection.target_port(),
                required: connection.target_required(),
                exports: connection.exports_across_instances(),
                demand_only: connection.is_demand_only_root(),
            })
            .collect();
        Self {
            binding: B::IDENTITY,
            input: *input.identity(),
            discovered_root: R::DISCOVERED_ROOT,
            root,
            stage_key: None,
        }
    }
    pub fn with_stage_key<Key: Serialize>(mut self, key: &ApplicationEditEnvelopeKey<Key>) -> Self {
        self.stage_key = key.stage_key_identity();
        self
    }
}
impl<Key: Serialize> ApplicationEditEnvelopeKey<Key> {
    /// One full intent binds the explicit execution mode and original stage order.
    pub fn intent(
        &self,
        order: ApplicationEditEnvelopeOrder,
        stages: &[ApplicationEditStageIntent],
    ) -> Result<ApplicationEditIntentIdentity, ApplicationValueEncodeDenial> {
        super::super::canonical_identity(
            "worth-query.edit-envelope-intent.v2",
            &self.namespace,
            &(self.canonical.identity, order, stages),
        )
        .map(|canonical| ApplicationEditIntentIdentity {
            identity: canonical.identity,
            order,
        })
        .map_err(envelope_encoding_denial)
    }

    /// Retries borrow the original encoded input; they do not re-encode it.
    pub fn stage_with_encoded_input<'a, S, B>(
        &'a self,
        input: &ApplicationEncodedInput<B::InputBinding>,
        ordinal: usize,
    ) -> Result<ApplicationMutationIdentities<'a, S, B>, ApplicationMutationIdentityDenial>
    where
        S: ApplicationSchema,
        B: ApplicationMutationBinding<S, IdempotencyKey = Key>,
    {
        let stage = self.stage_canonical(ordinal)?;
        Ok(ApplicationMutationIdentities {
            key: &self.key,
            input: MutationInput::Shared(input.shared_input().clone()),
            key_identity: self.canonical.identity,
            stage: Some(ApplicationEditStageIdentity {
                ordinal,
                identity: stage.identity,
            }),
            input_identity: *input.identity(),
            work: input.canonical_work().combine(self.stage_work(stage)),
            capture: input.canonical_input().cloned(),
            marker: PhantomData,
        })
    }
}
