use serde::{Deserialize, Serialize};

use crate::history::data::{CommitId, ReceiptParents};

/// Ordered immutable parentage for a committed history fact.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RelationalCommitParentage {
    parents: ReceiptParents,
}

impl RelationalCommitParentage {
    pub(crate) fn from_receipt(parents: ReceiptParents) -> Self {
        Self { parents }
    }

    pub(crate) fn receipt_parents(&self) -> ReceiptParents {
        self.parents
    }

    pub fn as_slice(&self) -> &[CommitId] {
        self.parents.as_slice()
    }

    pub fn is_root(&self) -> bool {
        self.parents.is_empty()
    }
}
