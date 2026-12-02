use crate::transactions::data::intents::mutation_intent::MutationIntent;
use crate::transactions::data::primitives::{RecordRef, TransactionId};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MergedCommitPlan {
    pub transaction_id: TransactionId,
    pub merged_intents: Vec<MutationIntent>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthoritativeApplyPlan<'a> {
    pub transaction_id: TransactionId,
    pub version_id: crate::identity::data::VersionId,
    /// Borrowed from the merged plan being applied; owned only by a phase
    /// that derives its own intents.
    pub merged_intents: std::borrow::Cow<'a, [MutationIntent]>,
}

impl AuthoritativeApplyPlan<'_> {
    /// Intent slots this plan owns; borrowed intents are funded by their owner.
    pub fn owned_intent_capacity(&self) -> usize {
        match &self.merged_intents {
            std::borrow::Cow::Owned(intents) => intents.capacity(),
            std::borrow::Cow::Borrowed(_) => 0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UndoRecord {
    pub record: RecordRef,
    pub detail: String,
}
