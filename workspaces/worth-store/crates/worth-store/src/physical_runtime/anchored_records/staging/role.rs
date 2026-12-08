//! What a publication does with the staging ledger, decided against the same
//! protected root as the publication's own anchor, before any effect.

use std::collections::BTreeSet;

use worth_store_physical_format::PersistedRecordIdentity;

use super::super::publication::admission::AdmittedMembers;
use super::super::{AnchoredRecordPublicationFailure, AnchoredRecords};
use super::ledger::EMPTY_LEDGER_PAYLOAD;
use super::member::StagingToken;
use super::AnchoredRecordStagingRefusal as Refusal;
use crate::physical_runtime::PhysicalRecordReader;

type Failure = AnchoredRecordPublicationFailure;

/// The staging role of a publication; ordinary publications have none.
pub(in crate::physical_runtime::anchored_records) enum StagingRole {
    /// A ledger step links to the selected frame and preserves the chain.
    LedgerAppend,
    /// A reset releases the verified records named by the expected ledger.
    LedgerClear(Vec<PersistedRecordIdentity>),
    /// A session's final value: its staged members are adopted, and the same
    /// root step empties the ledger, releasing every record it reaches that
    /// the value does not adopt.
    Adopt(StagedAdoption),
}

/// The session a final value adopts from, and the ledger generation that
/// session last wrote.
pub(in crate::physical_runtime::anchored_records) struct StagedAdoption {
    pub(super) token: StagingToken,
    pub(super) ledger_generation: u64,
}

/// The ledger advance a final value makes in its anchor step.
pub(in crate::physical_runtime::anchored_records) struct LedgerAdvance {
    pub(in crate::physical_runtime::anchored_records) expected_generation: u64,
    /// The ledger's records less the adopted ones (sorted, unique).
    pub(in crate::physical_runtime::anchored_records) released: Vec<PersistedRecordIdentity>,
    pub(in crate::physical_runtime::anchored_records) payload: &'static [u8],
}

impl AnchoredRecords<'_> {
    /// Admits each staged member against the session's ledger in `reader`'s
    /// root and plans the ledger advance. Without an adoption, a staged
    /// member refuses: nothing but its own session's final value adopts it.
    pub(in crate::physical_runtime::anchored_records) fn decide_adoption(
        &self,
        reader: &PhysicalRecordReader,
        adoption: Option<&StagedAdoption>,
        members: &AdmittedMembers,
        interruption: Option<&worth_execution::ExecutionInterruptionView>,
    ) -> Result<Option<LedgerAdvance>, Failure> {
        let Some(adoption) = adoption else {
            return match members.staged().next() {
                Some((index, _)) => {
                    Err(Failure::Staging(Refusal::StagedMemberNotAdmitted { index }))
                }
                None => Ok(None),
            };
        };
        let ledger = self
            .ledger(reader)
            .map_err(Failure::Read)?
            .filter(|ledger| {
                ledger.generation() == adoption.ledger_generation && ledger.owned_by(adoption.token)
            })
            .ok_or(Failure::Staging(Refusal::Superseded))?;
        let roster = ledger.roster(reader, interruption)?;
        let mut adopted = BTreeSet::new();
        for (index, member) in members.staged() {
            if member.session() != adoption.token || !roster.lists(&member.locator()) {
                return Err(Failure::Staging(Refusal::StagedMemberNotAdmitted { index }));
            }
            adopted.insert(member.locator().record().persisted());
        }
        Ok(Some(LedgerAdvance {
            expected_generation: ledger.generation(),
            released: roster.released_except(&adopted),
            payload: EMPTY_LEDGER_PAYLOAD,
        }))
    }
}
