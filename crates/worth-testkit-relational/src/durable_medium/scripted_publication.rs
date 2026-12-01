//! Physical answers for queued public medium appends.
use super::bytes::ByteJournal;
use worth_relational::facade::durability::DurablePublicationFate;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScriptedPublication {
    ProvenNoEffect,
    IndeterminateWithoutEffect,
    IndeterminateAfterEffect,
}
impl ScriptedPublication {
    pub(super) fn answer(
        self,
        journal: &mut ByteJournal,
        position: u64,
        bytes: &[u8],
    ) -> DurablePublicationFate<worth_relational::facade::durability::RelationalDurableMediumFailure>
    {
        match self {
            Self::ProvenNoEffect => DurablePublicationFate::ProvenNoEffect {
                detail: worth_relational::facade::durability::RelationalDurableMediumStop::Storage
                    .into(),
            },
            Self::IndeterminateWithoutEffect => DurablePublicationFate::Indeterminate {
                detail: worth_relational::facade::durability::RelationalDurableMediumStop::Storage
                    .into(),
            },
            Self::IndeterminateAfterEffect => {
                if journal.head().checked_add(1) == Some(position) {
                    assert!(journal.publish(position, bytes));
                }
                DurablePublicationFate::Indeterminate {
                    detail:
                        worth_relational::facade::durability::RelationalDurableMediumStop::Storage
                            .into(),
                }
            }
        }
    }
}
