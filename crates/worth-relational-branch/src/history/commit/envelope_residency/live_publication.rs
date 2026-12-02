//! The journal placement of an exact resident envelope allocation.
use super::*;

impl RelationalCommitEnvelopeResidency {
    /// The journal entry that authenticated `envelope`, read in one lock with
    /// no Store read, decode or hash. Every installer of a Journal resident
    /// proved the entry's payload digest for that exact allocation: the live
    /// cutover's medium encoded it, `demand` readmission verified its frame
    /// against the entry, and `bind_recovered_positioned` re-digested it. Any
    /// recorded damage, Memory or selected-checkpoint backing, absent resident,
    /// other allocation or other position declines.
    pub fn live_journal_index(
        &self,
        envelope: &Arc<CanonicalCommitEnvelope>,
    ) -> Option<crate::history::commit::RetainedCanonicalIndex> {
        let state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        if state.damage.is_some() {
            return None;
        }
        let EnvelopeBacking::Journal { entry, .. } = &state.backing else {
            return None;
        };
        let resident = state.position.as_ref()?.resident()?;
        (Arc::ptr_eq(resident.canonical_arc(), envelope) && resident.position() == entry.position)
            .then(|| entry.clone())
    }
}
