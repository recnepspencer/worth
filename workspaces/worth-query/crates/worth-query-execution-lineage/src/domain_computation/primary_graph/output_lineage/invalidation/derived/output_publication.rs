//! Performed source completion installed with the original native settlement.
use super::*;

impl SourceInvalidationOwner {
    /// Actual producer publication carries its native source partition beside
    /// the sealed settlement. Ordinary reestablishment registers no completion.
    pub fn register_completed_settlement(
        &self,
        registration: SettlementRegistration,
        partition: Option<[u8; 32]>,
    ) -> Result<(), SettlementRegistrationStop> {
        let prepared = self.prepare_settlement_at_basis(
            registration,
            RegistrationReadBasis::RetainedReadAllowed,
            RegistrationOutputBasis::Ordinary,
            SettlementPublication::Completed(partition),
        )?;
        let cleanup = prepared
            .install()
            .map_err(|stopped| SettlementRegistrationStop::Edit(stopped.reason()))?;
        drop(cleanup);
        Ok(())
    }
}

impl SourceInvalidationOwner {
    pub(in super::super) fn register_readmitted_settlement(
        &self,
        registration: SettlementRegistration,
    ) -> Result<(), SettlementRegistrationStop> {
        let prepared = self.prepare_settlement_at_basis(
            registration,
            RegistrationReadBasis::CurrentOnly,
            RegistrationOutputBasis::Ordinary,
            SettlementPublication::Readmitted,
        )?;
        let cleanup = prepared
            .install()
            .map_err(|stopped| SettlementRegistrationStop::Edit(stopped.reason()))?;
        drop(cleanup);
        Ok(())
    }
}

impl SettlementPublication {
    pub(super) fn prepare_cues(
        self,
        state: &mut super::super::mark_state::MarkState,
        identity: &Arc<RecordedSettlementIdentity>,
        stable: bool,
    ) -> Result<Option<completion_cues::PreparedCompletionCues>, CompanionPreflightStop> {
        let partition = match self {
            Self::None => return Ok(None),
            Self::Readmitted => None,
            Self::Completed(partition) => partition,
        };
        let mut affected =
            super::super::selection_publication::record(state, identity, partition, stable)?;
        if let Some(partition) = partition {
            let available =
                super::super::output_availability::record_completion(state, identity, partition)?;
            affected = affected.union(available);
        }
        completion_cues::PreparedCompletionCues::prepare(state, &affected).map(Some)
    }
}
