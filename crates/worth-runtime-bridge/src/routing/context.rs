use std::sync::Arc;

use crate::clone_budget::CheapClone;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeMappingContext {
    canonical_basis: Arc<str>,
    digest: Arc<str>,
}

impl BridgeMappingContext {
    pub fn empty() -> Self {
        let basis = "mapping-context|empty";
        Self {
            canonical_basis: Arc::from(basis),
            digest: crate::canonical_digest::canonical_digest(basis)
                .for_domain("mapping-context")
                .into(),
        }
    }

    pub fn digest(&self) -> &str {
        self.digest.as_ref()
    }

    pub fn canonical_basis(&self) -> &str {
        self.canonical_basis.as_ref()
    }
}

impl Default for BridgeMappingContext {
    fn default() -> Self {
        Self::empty()
    }
}

impl CheapClone for BridgeMappingContext {}
