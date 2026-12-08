use std::{fmt, sync::Arc};

use worth_foundational::facade::{
    seal_secret, AspectFieldLocator, AspectValue, HomeIdentity, KeyManagementProvider,
    KmsScopeName, PreparedSecretSeal, SecretCustodyDenial, SecretFieldBinding, SecretPlaintext,
};

use crate::identity::data::EntityId;

/// An authored field value awaiting key custody. It has no wire representation.
#[derive(Clone)]
pub struct PendingSecretField(Arc<SealingInput>);

struct SealingInput {
    provider: Arc<dyn KeyManagementProvider>,
    home: HomeIdentity,
    scope: KmsScopeName,
    plaintext: SecretPlaintext,
}

impl PendingSecretField {
    pub fn new(
        provider: Arc<dyn KeyManagementProvider>,
        home: HomeIdentity,
        scope: KmsScopeName,
        plaintext: SecretPlaintext,
    ) -> Self {
        Self(Arc::new(SealingInput {
            provider,
            home,
            scope,
            plaintext,
        }))
    }

    pub fn prepare(&self) -> Result<PreparedSecretField, SecretCustodyDenial> {
        let seal = PreparedSecretSeal::prepare(&*self.0.provider, &self.0.scope)?;
        Ok(PreparedSecretField(Arc::new(PreparedFieldSeal {
            seal,
            home: self.0.home,
            plaintext: self.0.plaintext.clone(),
        })))
    }

    pub fn seal(
        &self,
        entity: EntityId,
        locator: &AspectFieldLocator,
    ) -> Result<AspectValue, SecretCustodyDenial> {
        let binding = field_binding(self.0.home, entity, locator, &self.0.scope)?;
        seal_secret(&*self.0.provider, binding, &self.0.plaintext).map(AspectValue::InlineBytes)
    }
}

impl fmt::Debug for PendingSecretField {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        output.write_str("PendingSecretField([redacted])")
    }
}

impl PartialEq for PendingSecretField {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for PendingSecretField {}

/// A creation field whose provider has already accepted its key.
#[derive(Clone)]
pub struct PreparedSecretField(Arc<PreparedFieldSeal>);

struct PreparedFieldSeal {
    seal: PreparedSecretSeal,
    home: HomeIdentity,
    plaintext: SecretPlaintext,
}

impl PreparedSecretField {
    pub fn seal(
        &self,
        entity: EntityId,
        locator: &AspectFieldLocator,
    ) -> Result<AspectValue, SecretCustodyDenial> {
        let binding = field_binding(self.0.home, entity, locator, self.0.seal.scope())?;
        self.0
            .seal
            .seal(binding, &self.0.plaintext)
            .map(AspectValue::InlineBytes)
    }

    pub fn retained_bytes(&self) -> usize {
        self.0
            .plaintext
            .retained_bytes()
            .saturating_add(self.0.seal.retained_bytes())
    }
}

impl fmt::Debug for PreparedSecretField {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        output.write_str("PreparedSecretField([redacted])")
    }
}

impl PartialEq for PreparedSecretField {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for PreparedSecretField {}

fn field_binding<'a>(
    home: HomeIdentity,
    entity: EntityId,
    locator: &'a AspectFieldLocator,
    scope: &'a KmsScopeName,
) -> Result<SecretFieldBinding<'a>, SecretCustodyDenial> {
    let [field] = locator.field_path().fields() else {
        return Err(SecretCustodyDenial::InvalidSecretValue);
    };
    Ok(SecretFieldBinding {
        home,
        entity: worth_foundational::facade::EntityId::new(
            worth_foundational::facade::PartitionId::new(entity.partition_value()),
            entity.local_slot_value(),
            entity.generation_value(),
        ),
        aspect: locator.aspect().aspect_key().as_str(),
        field: field.as_str(),
        scope,
    })
}
