//! The original Native receiver's journal and checkpoint namespace.
use worth_store::physical_runtime::AnchoredRecordName;
use worth_store_ordered_journal::facade::{
    OrderedJournalName, GLOBAL_RELATIONAL_CANONICAL_COMMITS,
};

pub const GLOBAL_RELATIONAL_CHECKPOINT_ANCHOR: &str = "global.relational.checkpoint";

#[derive(Clone, Copy)]
pub(crate) enum RelationalStorePlacement {
    Branched,
    Global,
}

impl RelationalStorePlacement {
    pub(crate) fn canonical(self) -> OrderedJournalName {
        match self {
            Self::Branched => OrderedJournalName::relational_canonical_commits(),
            Self::Global => OrderedJournalName::new(GLOBAL_RELATIONAL_CANONICAL_COMMITS)
                .expect("closed global journal name"),
        }
    }

    pub(super) fn transitions(self) -> Option<OrderedJournalName> {
        match self {
            Self::Branched => Some(OrderedJournalName::relational_branch_transitions()),
            Self::Global => None,
        }
    }

    pub(crate) fn checkpoint(self) -> AnchoredRecordName {
        AnchoredRecordName::new(match self {
            Self::Branched => "home.checkpoint",
            Self::Global => GLOBAL_RELATIONAL_CHECKPOINT_ANCHOR,
        })
        .expect("closed checkpoint anchor name")
    }
}
