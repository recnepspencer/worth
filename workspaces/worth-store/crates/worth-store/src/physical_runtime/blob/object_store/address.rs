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
