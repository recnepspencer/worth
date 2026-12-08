//! Deciding a request against the anchor's current value, before any effect:
//! an identical retry, a generation conflict, a full anchor table, carried
//! members the current value does not list, and the records the replacement
//! releases.

use std::collections::BTreeSet;

use worth_store_physical_format::{PersistedRecordIdentity, RecordAnchor, MAXIMUM_RECORD_ANCHORS};

use super::super::staging::{LedgerAdvance, StagingRole};
use super::super::{
    AnchoredRecordMembership, AnchoredRecordName, AnchoredRecordPublicationFailure, AnchoredRecords,
};
use super::admission::AdmittedMembers;

type Failure = AnchoredRecordPublicationFailure;

/// What the current value leaves for a request to do.
pub(super) enum CurrentDecision {
    /// The requested content is already durable at the target generation.
    AlreadyPublished(AnchoredRecordMembership),
    /// The request replaces the current value with generation `target`.
    /// `released` are the records only the replaced value reached: its own
    /// record and every member the request does not carry (sorted, unique).
    Replace {
        target: u64,
        released: Vec<PersistedRecordIdentity>,
        /// The staging ledger advance a session's final value makes.
        ledger: Option<LedgerAdvance>,
    },
}

/// The payload a request would publish.
#[derive(Debug, Clone, Copy)]
pub(super) struct RequestedPayload {
    pub(super) sha256: [u8; 32],
    pub(super) bytes: u64,
}

impl AnchoredRecords<'_> {
    /// Reads the current anchor and the current value's verified membership.
    /// A membership read only the release needs and that fails releases
    /// nothing: the replaced records then stay routed, never dropped unread.
    /// Cost: O(members) once the value is verified.
    pub(super) fn decide_against_current(
        &self,
        name: AnchoredRecordName,
        expected_generation: u64,
        payload: RequestedPayload,
        members: &AdmittedMembers,
        role: Option<StagingRole>,
        interruption: Option<&worth_execution::ExecutionInterruptionView>,
    ) -> Result<CurrentDecision, Failure> {
        let reader = self.reader().map_err(Failure::Read)?;
        let anchors = reader.selected_record_anchors();
        let current = anchors.get(name.anchor());
        let current_generation = current.map_or(0, RecordAnchor::generation);
        let Some(target) = expected_generation.checked_add(1) else {
            return Err(Failure::GenerationConflict {
                current: current_generation,
            });
        };
        let current_value = match current {
            Some(anchor) => match self.membership(&reader, name, anchor) {
                Ok(value) => Some(value),
                Err(failure) if anchor.generation() == target || members.carries_any() => {
                    return Err(Failure::Read(failure));
                }
                Err(_) => None,
            },
            None => None,
        };
        let adoption = match &role {
            Some(StagingRole::Adopt(adoption)) => Some(adoption),
            Some(StagingRole::LedgerAppend | StagingRole::LedgerClear(_)) | None => None,
        };
        let ledger = self.decide_adoption(&reader, adoption, members, interruption)?;
        if let Some(value) = current_value.as_ref().filter(|value| {
            value.selected.generation == target
                && value.holds_content(payload.sha256, payload.bytes, members.contents())
        }) {
            return Ok(CurrentDecision::AlreadyPublished(value.described(name)));
        }
        if current_generation != expected_generation {
            return Err(Failure::GenerationConflict {
                current: current_generation,
            });
        }
        if current.is_none() && anchors.iter().count() == MAXIMUM_RECORD_ANCHORS {
            return Err(Failure::AnchorTableFull);
        }
        let released = match role {
            Some(StagingRole::LedgerAppend) => {
                let previous = self.ledger(&reader).map_err(Failure::Read)?;
                // Only the predecessor link is carried. The old frame still
                // reaches every member it reached before the anchor advanced.
                members.require_carried_current(None, previous.map(|head| head.frame()))?;
                Vec::new()
            }
            Some(StagingRole::LedgerClear(released)) => released,
            Some(StagingRole::Adopt(_)) | None => {
                members.require_carried_current(current_value.as_deref(), None)?;
                match (current, current_value.as_deref()) {
                    (Some(anchor), Some(value)) => released_records(anchor, value, members),
                    _ => Vec::new(),
                }
            }
        };
        Ok(CurrentDecision::Replace {
            target,
            released,
            ledger,
        })
    }
}

/// The replaced value's record and its members, less every carried member.
/// Members are anchor-local: a member is only ever carried from the current
/// value of its own anchor, so no other anchor's value can list these records.
fn released_records(
    anchor: RecordAnchor,
    value: &super::super::membership::ValueMembership,
    members: &AdmittedMembers,
) -> Vec<PersistedRecordIdentity> {
    let carried = members.carried_records().collect::<BTreeSet<_>>();
    let mut released = value
        .members
        .iter()
        .map(|member| member.record().persisted())
        .chain(std::iter::once(anchor.record()))
        .filter(|record| !carried.contains(record))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>();
    released.shrink_to_fit();
    released
}
