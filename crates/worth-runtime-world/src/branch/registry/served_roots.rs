//! Every branch an adoption has selected as the serving root,
//! rebuilt on readmission from the durable root history.
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use super::ProductBranchRegistry;
use crate::identity::ProductBranchIncarnation;

pub(super) type ServedRoots = Arc<Mutex<BTreeSet<ProductBranchIncarnation>>>;

impl ProductBranchRegistry {
    /// Record a branch the root history selected.
    pub(crate) fn mark_served_root(&self, occurrence: ProductBranchIncarnation) {
        self.served_roots
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(occurrence);
    }

    pub(crate) fn served_as_root(&self, occurrence: ProductBranchIncarnation) -> bool {
        self.served_roots
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .contains(&occurrence)
    }
}
