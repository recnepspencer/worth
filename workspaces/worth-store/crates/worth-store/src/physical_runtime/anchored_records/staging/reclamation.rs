//! Releasing what staging left in the ledger: on abort, and for a session
//! that was dropped or whose runtime crashed or was reopened before it ended.
use std::collections::BTreeSet;

use super::super::{
    AnchoredRecordPublication, AnchoredRecordPublicationFailure, AnchoredRecordPublished,
    AnchoredRecords,
};
use super::ledger::{ledger_name, EMPTY_LEDGER_PAYLOAD};
use super::member::StagingToken;
use super::role::StagingRole;
use super::session::OpenStaging;
use super::AnchoredRecordStagingRefusal as Refusal;
use crate::physical_runtime::{AdmittedRecordPlacementPolicy, PhysicalMutationDeadline};

type Failure = AnchoredRecordPublicationFailure;

/// What emptying the ledger released.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnchoredRecordStagingReclamation {
    /// The ledger held no staged record; nothing was written.
    Nothing,
    /// One root step stopped routing `records` ledgered records: the staged
    /// chunks and the ledger's superseded frames. Their space is retired once
    /// no reader still reaches an older root.
    Released { records: usize },
}

impl AnchoredRecords<'_> {
    /// Releases every record an abandoned staging session left in the ledger:
    /// a session dropped without finalizing or aborting, or one whose runtime
    /// crashed or was reopened. Refuses while a session of this runtime is
    /// open. `begin_staging` performs the same release first.
    pub fn reclaim_abandoned_staging(
        &self,
        placement: AdmittedRecordPlacementPolicy,
        deadline: PhysicalMutationDeadline,
    ) -> Result<AnchoredRecordStagingReclamation, Failure> {
        let owner = self.runtime.anchored_publication_owner();
        let (_open, _) = OpenStaging::open(&owner, &[ledger_name()])?;
        Ok(self.empty_ledger(None, placement, deadline)?.0)
    }

    /// Advances the ledger to an empty value that releases every record it
    /// reaches. With `owned`, the ledger must still be that session's at that
    /// generation. Returns what was released and the ledger's generation.
    pub(super) fn empty_ledger(
        &self,
        owned: Option<(StagingToken, u64)>,
        placement: AdmittedRecordPlacementPolicy,
        deadline: PhysicalMutationDeadline,
    ) -> Result<(AnchoredRecordStagingReclamation, u64), Failure> {
        let reader = self.reader().map_err(Failure::Read)?;
        let ledger = self.ledger(&reader).map_err(Failure::Read)?;
        let still_owned = |generation: u64, owns: bool| {
            owned.is_none_or(|(_, expected)| expected == generation && owns)
        };
        let Some(ledger) = ledger else {
            return match owned {
                Some(_) => Err(Failure::Staging(Refusal::Superseded)),
                None => Ok((AnchoredRecordStagingReclamation::Nothing, 0)),
            };
        };
        let owns = owned.is_some_and(|(token, _)| ledger.owned_by(token));
        if !still_owned(ledger.generation(), owns) {
            return Err(Failure::Staging(Refusal::Superseded));
        }
        if !ledger.holds_staged_records() {
            return Ok((
                AnchoredRecordStagingReclamation::Nothing,
                ledger.generation(),
            ));
        }
        let released = ledger
            .roster(&reader, None)?
            .released_except(&BTreeSet::new());
        drop(reader);
        let records = released.len();
        let publication = AnchoredRecordPublication::new(
            ledger_name(),
            ledger.generation(),
            EMPTY_LEDGER_PAYLOAD.to_vec(),
            placement,
            deadline,
        )
        .with_staging_role(StagingRole::LedgerClear(released));
        let receipt = self.publish(publication).map_err(|failure| match failure {
            Failure::GenerationConflict { .. } => Failure::Staging(Refusal::Superseded),
            failure => failure,
        })?;
        let reclaimed = match receipt {
            AnchoredRecordPublished::Published(_) => {
                AnchoredRecordStagingReclamation::Released { records }
            }
            AnchoredRecordPublished::AlreadyPublished(_) => match owned {
                Some(_) => return Err(Failure::Staging(Refusal::Superseded)),
                None => AnchoredRecordStagingReclamation::Nothing,
            },
        };
        Ok((reclaimed, receipt.version().generation()))
    }
}
