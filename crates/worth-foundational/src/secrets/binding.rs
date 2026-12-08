use crate::facade::{EntityId, HomeIdentity};

use super::{KeyVersion, KmsScopeName};

/// The location a version-one secret value is cryptographically bound to.
#[derive(Clone, Copy)]
pub struct SecretFieldBinding<'a> {
    pub home: HomeIdentity,
    pub entity: EntityId,
    pub aspect: &'a str,
    pub field: &'a str,
    pub scope: &'a KmsScopeName,
}

impl SecretFieldBinding<'_> {
    pub fn associated_data(self, version: KeyVersion) -> Vec<u8> {
        let mut data = b"worth.secret.envelope.v1\0".to_vec();
        data.extend_from_slice(&self.home.bytes());
        data.extend_from_slice(&self.entity.partition_id.as_u32().to_le_bytes());
        data.extend_from_slice(&self.entity.local_slot.as_u64().to_le_bytes());
        data.extend_from_slice(&self.entity.generation.as_u32().to_le_bytes());
        for name in [self.aspect, self.field, self.scope.as_str()] {
            data.extend_from_slice(&(name.len() as u64).to_le_bytes());
            data.extend_from_slice(name.as_bytes());
        }
        data.extend_from_slice(&version.get().to_le_bytes());
        data
    }
}
