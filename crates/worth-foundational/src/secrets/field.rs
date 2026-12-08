use std::{fmt, marker::PhantomData};

use serde::{Serialize, Serializer};

use super::SecretFieldSummary;

/// The ordinary read projection of a secret column whose revealed type is `T`.
pub struct SecretField<T> {
    summary: SecretFieldSummary,
    revealed: PhantomData<fn() -> T>,
}

impl<T> SecretField<T> {
    pub fn from_summary(summary: SecretFieldSummary) -> Self {
        Self {
            summary,
            revealed: PhantomData,
        }
    }

    pub fn summary(&self) -> &SecretFieldSummary {
        &self.summary
    }
}

impl<T> Clone for SecretField<T> {
    fn clone(&self) -> Self {
        Self::from_summary(self.summary.clone())
    }
}

impl<T> fmt::Debug for SecretField<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.summary.fmt(formatter)
    }
}

impl<T> Serialize for SecretField<T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.summary.serialize(serializer)
    }
}
