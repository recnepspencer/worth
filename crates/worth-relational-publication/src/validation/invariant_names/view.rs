//! Borrowed invariant naming posture at the retained proposal basis.
use super::{
    contracts, CustomInvariantNameView, Denial, PendingCommitNames, PendingRecordName,
    PersistentNameObservationView, RecordName,
};
use contracts::history::data::coordinates::CommitId;
use contracts::lineage::data::name_resolution::{
    InvariantNameTarget, PersistentNameKey, PersistentNameOfRecord,
    PersistentNameResolutionOutcome, PersistentNameSelection,
};
use contracts::lineage::data::{
    LineageRecordTarget, PersistentNameBirthParts, PersistentNameSubjectKind,
};
use worth_foundational::facade::AggregateIdentity;
use worth_relational_lineage::internal_port::lineage::access::invariant_group_names::PendingGroupNames;
use worth_relational_lineage::internal_port::lineage::access::invariant_name_resolution::resolve_invariant_name;

/// Committed names at the basis, overlaid with the commit's own when
/// proposed. An empty branch has no committed names.
pub(super) struct ProposalNames<'v> {
    pub(super) committed: Option<PersistentNameObservationView<'v>>,
    pub(super) commit: CommitId,
    pub(super) pending: Option<&'v PendingCommitNames>,
    pub(super) group_preview: &'v dyn Fn() -> Result<Option<&'v PendingGroupNames>, Denial>,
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
        if subject == PersistentNameSubjectKind::Group {
            let group = AggregateIdentity::from_bytes(*digest);
            if (self.group_preview)()
                .ok()
                .flatten()
                .and_then(|names| names.scheme_of(group))
                .is_some()
            {
                return Some(PersistentNameKey::Group(group));
            }
        }
        self.pending
            .and_then(|pending| pending.recorded_name(subject, digest))
            .or_else(|| self.committed?.recorded_name(subject, digest))
    }

    fn scheme_of(&self, name: PersistentNameKey) -> Option<&str> {
        if let PersistentNameKey::Group(group) = name
            && let Some(scheme) = (self.group_preview)()
                .ok()
                .flatten()
                .and_then(|names| names.scheme_of(group))
        {
            return Some(scheme);
        }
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
        selection: &PersistentNameSelection,
        admit: &mut dyn FnMut(u64, u64) -> Result<(), Denial>,
    ) -> Result<PersistentNameResolutionOutcome<InvariantNameTarget>, Denial> {
        let groups = if held.subject_kind() == PersistentNameSubjectKind::Group {
            (self.group_preview)()?
        } else {
            None
        };
        resolve_invariant_name(
            self.committed,
            self.pending.map(|names| (self.commit, names, groups)),
            held,
            selection,
            admit,
        )
    }

    fn group_of_member(
        &self,
        scheme: &str,
        member: contracts::lineage::data::PersistentNameIdentity,
    ) -> Result<Option<PersistentNameKey>, Denial> {
        let committed = self
            .committed
            .as_ref()
            .and_then(|view| view.group_of_member(scheme, &member));
        match (self.group_preview)()?.filter(|names| names.touches_scheme(scheme)) {
            Some(names) => Ok(names.group_of_member(scheme, member, committed)),
            None => Ok(committed),
        }
    }
}
