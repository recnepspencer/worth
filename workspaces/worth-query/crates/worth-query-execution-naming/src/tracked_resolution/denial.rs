//! Typed refusals of tracked persistent-name resolution.

use std::fmt;

use worth_query_declaration::facade::application_naming::{NameResolutionDenial, NoNameOwner};
use worth_query_execution_foundation::facade::installed_naming::ExecutionNameReadDenial;

/// Why a tracked `resolve` of a held `WorthQueryName<K>` refused: one of
/// resolution's own typed outcomes, or a read refusal. `O` is the owner
/// handle its candidates carry.
pub enum ExecutionNameResolveDenial<K, O = NoNameOwner> {
    Resolution(NameResolutionDenial<K, O>),
    Read(ExecutionNameReadDenial),
}

impl<K, O> ExecutionNameResolveDenial<K, O> {
    /// The same refusal with each candidate's owners mapped through `map`.
    pub fn map_owners<P>(self, map: impl FnMut(O) -> P) -> ExecutionNameResolveDenial<K, P> {
        match self {
            Self::Resolution(denial) => {
                ExecutionNameResolveDenial::Resolution(denial.map_owners(map))
            }
            Self::Read(denial) => ExecutionNameResolveDenial::Read(denial),
        }
    }
}

impl<K, O: Clone> Clone for ExecutionNameResolveDenial<K, O> {
    fn clone(&self) -> Self {
        match self {
            Self::Resolution(denial) => Self::Resolution(denial.clone()),
            Self::Read(denial) => Self::Read(denial.clone()),
        }
    }
}

impl<K, O: PartialEq> PartialEq for ExecutionNameResolveDenial<K, O> {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Resolution(a), Self::Resolution(b)) => a == b,
            (Self::Read(a), Self::Read(b)) => a == b,
            _ => false,
        }
    }
}

impl<K, O: Eq> Eq for ExecutionNameResolveDenial<K, O> {}

impl<K, O: fmt::Debug> fmt::Debug for ExecutionNameResolveDenial<K, O> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Resolution(denial) => formatter.debug_tuple("Resolution").field(denial).finish(),
            Self::Read(denial) => formatter.debug_tuple("Read").field(denial).finish(),
        }
    }
}

impl<K, O> fmt::Display for ExecutionNameResolveDenial<K, O> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Resolution(denial) => fmt::Display::fmt(denial, formatter),
            Self::Read(denial) => fmt::Display::fmt(denial, formatter),
        }
    }
}

impl<K, O: fmt::Debug> std::error::Error for ExecutionNameResolveDenial<K, O> {}

impl<K, O> From<ExecutionNameReadDenial> for ExecutionNameResolveDenial<K, O> {
    fn from(denial: ExecutionNameReadDenial) -> Self {
        Self::Read(denial)
    }
}

impl<K, O> From<NameResolutionDenial<K, O>> for ExecutionNameResolveDenial<K, O> {
    fn from(denial: NameResolutionDenial<K, O>) -> Self {
        Self::Resolution(denial)
    }
}
