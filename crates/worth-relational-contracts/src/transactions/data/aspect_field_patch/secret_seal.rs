use std::{fmt, sync::Arc};

use worth_foundational::facade::{
    seal_secret, AspectFieldLocator, AspectValue, HomeIdentity, KeyManagementProvider,
    KmsScopeName, SecretCustodyDenial, SecretFieldBinding, SecretPlaintext,
};

use crate::identity::data::EntityId;

/// A private creation input with no canonical wire representation.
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

    pub fn retained_bytes(&self) -> usize {
        self.0.plaintext.retained_bytes()
    }

    pub fn seal(
        &self,
        entity: EntityId,
        locator: &AspectFieldLocator,
    ) -> Result<AspectValue, SecretCustodyDenial> {
        let [field] = locator.field_path().fields() else {
            return Err(SecretCustodyDenial::InvalidSecretValue);
        };
        let binding = SecretFieldBinding {
            home: self.0.home,
            entity: worth_foundational::facade::EntityId::new(
                worth_foundational::facade::PartitionId::new(entity.partition_value()),
                entity.local_slot_value(),
                entity.generation_value(),
            ),
            aspect: locator.aspect().aspect_key().as_str(),
            field: field.as_str(),
            scope: &self.0.scope,
        };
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
