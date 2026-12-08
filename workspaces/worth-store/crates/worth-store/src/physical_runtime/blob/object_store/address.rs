use std::borrow::Borrow;

use super::BlobError;

/// A validated namespace for named blobs.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BlobNamespace(String);

impl BlobNamespace {
    pub fn parse(value: &str) -> Result<Self, BlobError> {
        if !(1..=128).contains(&value.len())
            || value.starts_with('.')
            || value.ends_with('.')
            || !value.bytes().all(|byte| {
                byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"._-".contains(&byte)
            })
        {
            return Err(BlobError::InvalidNamespace);
        }
        Ok(Self(value.into()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A nonempty UTF-8 object key ordered by its bytes.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BlobKey(String);

impl BlobKey {
    pub fn parse(value: &str) -> Result<Self, BlobError> {
        Self::validate_prefix(value)?;
        if value.is_empty() {
            return Err(BlobError::InvalidKey);
        }
        Ok(Self(value.into()))
    }

    /// The empty prefix selects every key in the namespace.
    pub fn validate_prefix(prefix: &str) -> Result<(), BlobError> {
        if prefix.len() > 1024 || prefix.as_bytes().contains(&0) {
            return Err(BlobError::InvalidKey);
        }
        Ok(())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Borrow<str> for BlobKey {
    fn borrow(&self) -> &str {
        self.as_str()
    }
}

/// Ordered catalog bytes. The length prefix gives every namespace its own
/// contiguous interval, including namespaces that share a textual prefix.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::physical_runtime::blob) struct CatalogKey(Vec<u8>);

impl CatalogKey {
    pub(in crate::physical_runtime::blob) fn object(
        namespace: &BlobNamespace,
        key: &BlobKey,
    ) -> Self {
        Self::prefix(namespace, key.as_str())
    }

    pub(in crate::physical_runtime::blob) fn prefix(
        namespace: &BlobNamespace,
        prefix: &str,
    ) -> Self {
        let namespace = namespace.as_str().as_bytes();
        let mut bytes = Vec::with_capacity(1 + namespace.len() + prefix.len());
        bytes.push(namespace.len() as u8);
        bytes.extend_from_slice(namespace);
        bytes.extend_from_slice(prefix.as_bytes());
        Self(bytes)
    }

    pub(in crate::physical_runtime::blob) fn as_bytes(&self) -> &[u8] {
        &self.0
    }

    pub(in crate::physical_runtime::blob) fn into_bytes(self) -> Vec<u8> {
        self.0
    }

    pub(in crate::physical_runtime::blob) fn decode(
        bytes: &[u8],
    ) -> Result<(BlobNamespace, BlobKey), BlobError> {
        let (&namespace_len, bytes) = bytes.split_first().ok_or(BlobError::StorageUnavailable)?;
        let (namespace, key) = bytes
            .split_at_checked(usize::from(namespace_len))
            .ok_or(BlobError::StorageUnavailable)?;
        let namespace =
            std::str::from_utf8(namespace).map_err(|_| BlobError::StorageUnavailable)?;
        let key = std::str::from_utf8(key).map_err(|_| BlobError::StorageUnavailable)?;
        Ok((BlobNamespace::parse(namespace)?, BlobKey::parse(key)?))
    }
}
