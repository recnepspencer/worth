//! Borrowed invariant naming posture at the retained proposal basis.
use super::{
    contracts, CustomInvariantNameView, Denial, PendingCommitNames, PendingRecordName,
    PersistentNameObservationView, RecordName,
};
use contracts::lineage::data::name_resolution::{PersistentNameKey, PersistentNameOfRecord};
use contracts::lineage::data::{
    LineageRecordTarget, PersistentNameBirthParts, PersistentNameSubjectKind,
};

/// Committed names at the basis, overlaid with the commit's own when
/// proposed. An empty branch has no committed names.
pub(super) struct ProposalNames<'v> {
    pub(super) committed: Option<PersistentNameObservationView<'v>>,
    pub(super) pending: Option<&'v PendingCommitNames>,
    pub(super) groups_may_change: bool,
}

impl CustomInvariantNameView for ProposalNames<'_> {
    fn record_name(&self, record: LineageRecordTarget) -> RecordName {
        let pending = self.pending.and_then(|pending| pending.record_name(record));
        if let Some(PendingRecordName::Named(name)) = pending {
            return RecordName::Named(name);
        }
        let committed = match self.committed.map(|view| view.name_of_record(record)) {
            Some(PersistentNameOfRecord::Live { name, .. }) => RecordName::Named(name),
            Some(PersistentNameOfRecord::Ended { .. }) => RecordName::Ended,
            Some(PersistentNameOfRecord::Unnamed) | None => RecordName::Unnamed,
        };
        // A record the commit retires ends the name it carried; one it never
        // carried a name stays unnamed.
        match (pending, committed) {
            (Some(PendingRecordName::Ended), RecordName::Named(_)) => RecordName::Ended,
            (_, committed) => committed,
        }
    }

    fn recorded_name(
        &self,
        subject: PersistentNameSubjectKind,
        digest: &[u8; 32],
    ) -> Option<PersistentNameKey> {
        self.pending
            .and_then(|pending| pending.recorded_name(subject, digest))
            .or_else(|| self.committed?.recorded_name(subject, digest))
    }

    fn scheme_of(&self, name: PersistentNameKey) -> Option<&str> {
        match self.pending.and_then(|pending| pending.birth_of(name)) {
            Some(birth) => Some(birth.parts().scheme_id()),
            None => self.committed.as_ref()?.scheme_of(name),
        }
    }

    fn birth_of(&self, name: PersistentNameKey) -> Option<&PersistentNameBirthParts> {
        match self.pending.and_then(|pending| pending.birth_of(name)) {
            Some(birth) => Some(birth.parts()),
            None => self.committed.as_ref()?.birth_of(name),
        }
    }

    fn born_record(&self, name: PersistentNameKey) -> Option<LineageRecordTarget> {
        self.pending?.born_record(name)
    }

    fn resolve(
        &self,
        held: PersistentNameKey,
        selection: &contracts::lineage::data::name_resolution::PersistentNameSelection,
        admit: &mut dyn FnMut(u64, u64) -> Result<(), Denial>,
    ) -> Result<contracts::lineage::data::name_resolution::PersistentNameResolutionOutcome, Denial>
    {
        use contracts::lineage::data::name_resolution::PersistentNameTarget;
        if held.subject_kind() == PersistentNameSubjectKind::Group && self.groups_may_change {
            return Err(Denial::Unavailable);
        }
        let answer = self
            .committed
            .as_ref()
            .ok_or(Denial::Unavailable)?
            .resolve_admitted(held, selection, admit)?;
        if held.subject_kind() != PersistentNameSubjectKind::Group
            && let Some(pending) = self
                .pending
                .filter(|pending| pending.changes_record_names())
        {
            // Live names resolve to themselves. A changed record or an older
            // retired frontier needs the pending successor relation.
            if answer.footprint.live.is_empty() || !answer.footprint.ended_lineages.is_empty() {
                return Err(Denial::Unavailable);
            }
            for target in &answer.footprint.live {
                admit(1, 0)?;
                let record = match target {
                    PersistentNameTarget::Entity { entity, .. } => {
                        LineageRecordTarget::Entity(*entity)
                    }
                    PersistentNameTarget::Relation { relation, .. } => {
                        LineageRecordTarget::Relation(*relation)
                    }
                    PersistentNameTarget::Group { .. } => return Err(Denial::Unavailable),
                };
                if pending.record_name(record).is_some() {
                    return Err(Denial::Unavailable);
                }
            }
        }
        Ok(answer)
    }

    fn group_of_member(
        &self,
        scheme: &str,
        member: contracts::lineage::data::PersistentNameIdentity,
    ) -> Result<Option<PersistentNameKey>, Denial> {
        if self.groups_may_change {
            return Err(Denial::Unavailable);
        }
        Ok(self
            .committed
            .as_ref()
            .and_then(|view| view.group_of_member(scheme, &member)))
    }
}
