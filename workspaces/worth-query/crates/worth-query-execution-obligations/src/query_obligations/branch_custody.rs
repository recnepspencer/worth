//! Index open work by its owning branch occurrence as the journal is admitted.
use super::*;
use std::{collections::BTreeSet, num::NonZeroU64};
use worth_foundational::facade::ManagedRunObligationIdentity;

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum Scope {
    Occurrence(DurableProductBranchIncarnation),
    LegacyResource(String),
    LegacyOriginal { name: String, ordinal: u64 },
}

impl Scope {
    fn matches(&self, branch: DurableProductBranchIncarnation, name: &str) -> bool {
        match self {
            Self::Occurrence(held) => *held == branch,
            Self::LegacyResource(held) => held == name,
            Self::LegacyOriginal {
                name: held,
                ordinal,
            } => held == name && *ordinal == branch.ordinal(),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum Subject {
    Acquisition(NonZeroU64),
    OriginalOperation(ProgramSupportObligationIdentity),
    ManagedRun(ManagedRunObligationIdentity),
    Conditional([u8; 32]),
    BranchAdoption(DurableCompositePublicationAttemptIdentity),
    StoppedAdoption(DurableCompositePublicationAttemptIdentity),
}

#[derive(Clone, Debug, Default)]
pub(super) struct BranchCustody {
    scopes: BTreeMap<Subject, Vec<Scope>>,
    open: BTreeMap<Scope, BTreeSet<Subject>>,
}

impl BranchCustody {
    pub(super) fn is_open(
        &self,
        branch: DurableProductBranchIncarnation,
        name: &str,
        pending: Option<&QueryObligationFrame>,
        run_released: impl Fn(ManagedRunObligationIdentity) -> bool,
    ) -> bool {
        let unsettled = |subjects: &BTreeSet<Subject>| {
            subjects.iter().any(|subject| match subject {
                Subject::ManagedRun(identity) => !run_released(*identity),
                _ => true,
            })
        };
        self.open
            .get(&Scope::Occurrence(branch))
            .is_some_and(unsettled)
            || self
                .open
                .get(&Scope::LegacyResource(name.to_owned()))
                .is_some_and(unsettled)
            || self
                .open
                .get(&Scope::LegacyOriginal {
                    name: name.to_owned(),
                    ordinal: branch.ordinal(),
                })
                .is_some_and(unsettled)
            || pending
                .and_then(acquisition)
                .is_some_and(|(_, scopes)| scopes.iter().any(|scope| scope.matches(branch, name)))
    }

    pub(super) fn owns_original(
        &self,
        identity: ProgramSupportObligationIdentity,
        branch: DurableProductBranchIncarnation,
        name: &str,
        pending: Option<&QueryObligationFrame>,
    ) -> bool {
        let subject = Subject::OriginalOperation(identity);
        let held = |scopes: &[Scope]| scopes.iter().any(|scope| scope.matches(branch, name));
        self.scopes.get(&subject).is_some_and(|scopes| held(scopes))
            || pending
                .filter(|frame| {
                    matches!(
                        frame.record(),
                        QueryObligationRecord::OriginalOperation(
                            QueryOriginalOperationRecord::Retain(_)
                        )
                    )
                })
                .and_then(acquisition)
                .is_some_and(|(prepared, scopes)| prepared == subject && held(&scopes))
    }

    pub(super) fn apply(&mut self, frame: &QueryObligationFrame) {
        if let Some(subject) = release(frame.record()) {
            self.release(subject);
        } else if let Some((subject, scopes)) = acquisition(frame) {
            self.retain(subject, scopes);
        }
    }

    fn release(&mut self, subject: Subject) {
        for scope in self.scopes.remove(&subject).unwrap_or_default() {
            let open = self.open.get_mut(&scope).expect("indexed open obligation");
            open.remove(&subject);
            if open.is_empty() {
                self.open.remove(&scope);
            }
        }
    }

    fn retain(&mut self, subject: Subject, mut scopes: Vec<Scope>) {
        if self.scopes.contains_key(&subject) {
            return;
        }
        scopes.sort_unstable();
        scopes.dedup();
        for scope in &scopes {
            self.open.entry(scope.clone()).or_default().insert(subject);
        }
        self.scopes.insert(subject, scopes);
    }
}

/// Validate occurrence metadata for the acquisition families carried by v3.
/// Existing attempt and snapshot records carry their association in the payload.
pub(super) fn validate_scope(
    home: HomeIdentity,
    record: &QueryObligationRecord,
    branch: Option<DurableProductBranchIncarnation>,
) -> Result<(), QueryObligationDenial> {
    let Some(branch) = branch else {
        return Ok(());
    };
    if branch.owner().home() != home {
        return Err(QueryObligationDenial::ForeignHome);
    }
    use QueryObligationRecord as Record;
    match record {
        Record::OriginalOperation(QueryOriginalOperationRecord::Retain(_))
        | Record::Resource(QueryResourceRecord::Retain(_))
        | Record::ManagedRun(QueryManagedRunRecord::Retain(_))
        | Record::ManagedCleanup(QueryManagedCleanupRecord::Retain(_)) => Ok(()),
        _ => Err(QueryObligationDenial::ObligationSubjectMismatch),
    }
}

fn acquisition(frame: &QueryObligationFrame) -> Option<(Subject, Vec<Scope>)> {
    use QueryObligationRecord as Record;
    use Scope::Occurrence;
    let explicit = frame.branch.map(Occurrence);
    let (subject, scopes) = match frame.record() {
        Record::OriginalOperation(QueryOriginalOperationRecord::Retain(row)) => {
            let scope = if let Some(scope) = explicit {
                scope
            } else {
                Scope::LegacyOriginal {
                    name: row.data.branch.clone(),
                    ordinal: original_operation::codec::legacy_occurrence(&row.data.description)?,
                }
            };
            (Subject::OriginalOperation(row.identity), vec![scope])
        }
        Record::Resource(QueryResourceRecord::Retain(row)) => (
            Subject::Acquisition(row.identity.acquire_position()),
            vec![explicit.unwrap_or_else(|| Scope::LegacyResource(row.original.branch.clone()))],
        ),
        Record::ConditionalDecision(QueryConditionalDecisionRecord::Retain(row)) => {
            (Subject::Conditional(row.key), vec![Occurrence(row.product)])
        }
        Record::Adoption(QueryAdoptionRecord::RetainBranch(row)) => (
            Subject::BranchAdoption(row.attempt),
            vec![Occurrence(DurableProductBranchIncarnation::from_recorded(
                row.attempt.owner(),
                row.lifecycle,
            ))],
        ),
        Record::Adoption(QueryAdoptionRecord::RetainStopped(row)) => (
            Subject::StoppedAdoption(row.attempt),
            row.remaining
                .iter()
                .map(|(_, lifecycle, _)| {
                    Occurrence(DurableProductBranchIncarnation::from_recorded(
                        row.attempt.owner(),
                        *lifecycle,
                    ))
                })
                .collect(),
        ),
        Record::ManagedRun(QueryManagedRunRecord::Retain(row)) => {
            (Subject::ManagedRun(row.identity), vec![explicit?])
        }
        Record::ManagedCleanup(QueryManagedCleanupRecord::Retain(row)) => (
            Subject::Acquisition(row.identity.acquire_position()),
            vec![explicit?],
        ),
        _ => return None,
    };
    Some((subject, scopes))
}

fn release(record: &QueryObligationRecord) -> Option<Subject> {
    use QueryObligationRecord as Record;
    let position = match record {
        Record::OriginalOperation(QueryOriginalOperationRecord::Discharge { identity }) => {
            return Some(Subject::OriginalOperation(*identity));
        }
        Record::Resource(QueryResourceRecord::Discharge { identity }) => {
            identity.acquire_position()
        }
        Record::Resource(QueryResourceRecord::Handoff { identity, handoff })
            if handoff.release.is_some() =>
        {
            identity.acquire_position()
        }
        Record::ConditionalDecision(QueryConditionalDecisionRecord::Finish { key, .. }) => {
            return Some(Subject::Conditional(*key));
        }
        Record::Adoption(QueryAdoptionRecord::ReleaseBranch { attempt }) => {
            return Some(Subject::BranchAdoption(*attempt));
        }
        Record::Adoption(QueryAdoptionRecord::ReleaseStopped { attempt }) => {
            return Some(Subject::StoppedAdoption(*attempt));
        }
        Record::ManagedRun(QueryManagedRunRecord::Handoff {
            identity, posture, ..
        }) if posture.resources_released() => {
            return Some(Subject::ManagedRun(*identity));
        }
        Record::ManagedRun(QueryManagedRunRecord::Discharge { identity }) => {
            return Some(Subject::ManagedRun(*identity));
        }
        Record::ManagedCleanup(QueryManagedCleanupRecord::Discharge { identity }) => {
            identity.acquire_position()
        }
        Record::ColdRelease(row) => match row.subject() {
            QueryColdReleaseSubject::ManagedRun(identity) => {
                return Some(Subject::ManagedRun(identity))
            }
            subject => NonZeroU64::new(subject.acquire_position())?,
        },
        _ => return None,
    };
    Some(Subject::Acquisition(position))
}

#[cfg(test)]
mod tests {
    use super::*;
    use worth_foundational::facade::{DurableWorldOwnerIdentity, WorldOwnerSlotIdentity};

    #[test]
    fn a_version_two_original_does_not_follow_a_recreated_branch_name() {
        let home = HomeIdentity::from_observed_bytes([23; 16]).unwrap();
        let owner = DurableWorldOwnerIdentity::from_recorded(
            home,
            WorldOwnerSlotIdentity::from_recorded(1),
        );
        let old = DurableProductBranchIncarnation::from_recorded(owner, 8);
        let replacement = DurableProductBranchIncarnation::from_recorded(owner, 14);
        // The ten fields of the compact v2 Publication description. The
        // custody index needs only field three, the recorded occurrence.
        let description = rmp_serde::to_vec(&(
            "composition",
            "feature",
            old.ordinal(),
            (),
            (),
            (),
            (),
            1,
            1,
            (),
        ))
        .unwrap();
        let revision = CanonicalDigestId::new([42; 32]);
        let mut ledger = QueryObligationLedger::empty(home);
        let mut generations = QueryObligationPublicationGenerations::from_journal(&ledger);
        let installed = ledger
            .prepare(
                QueryProgramSupportRecord::Install { revision },
                &mut generations,
            )
            .unwrap();
        ledger.readmit(installed).unwrap();
        let identity =
            ProgramSupportObligationIdentity::from_recorded(home, NonZeroU64::new(2).unwrap());
        let frame = ledger
            .prepare(
                QueryOriginalOperationRecord::Retain(QueryOriginalOperationObligation {
                    identity,
                    data: QueryOriginalOperationData {
                        revision: *revision.bytes(),
                        program: "program".into(),
                        action: "edit".into(),
                        binding: "item".into(),
                        branch: "retired-name".into(),
                        description,
                    },
                    position: QueryOriginalOperationPosition::Initial,
                }),
                &mut generations,
            )
            .unwrap();
        let cold = QueryObligationFrame::readmit(frame.bytes()).unwrap();
        ledger.readmit(cold).unwrap();
        assert!(ledger.has_open_branch_obligations(old, "retired-name", None, |_| false));
        assert!(ledger.owns_original_operation(identity, old, "retired-name", None));
        assert!(!ledger.has_open_branch_obligations(replacement, "retired-name", None, |_| false));
        assert!(!ledger.owns_original_operation(identity, replacement, "retired-name", None));
    }
}
