//! Index open work by its owning branch occurrence as the journal is admitted.
use super::*;
use std::{collections::BTreeSet, num::NonZeroU64};
use worth_foundational::facade::ManagedRunObligationIdentity;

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
    scopes: BTreeMap<Subject, Vec<DurableProductBranchIncarnation>>,
    open: BTreeMap<DurableProductBranchIncarnation, BTreeSet<Subject>>,
}

impl BranchCustody {
    /// Project only this occurrence's open subjects through the proven
    /// staged prefix. Unproven acquisitions keep it fenced until settlement.
    pub(super) fn is_open(
        &self,
        branch: DurableProductBranchIncarnation,
        pending: Option<&QueryObligationFrame>,
        staged: &[QueryObligationFrame],
        committed: impl Fn(&QueryObligationFrame) -> bool,
        run_released: impl Fn(ManagedRunObligationIdentity, Option<&QueryManagedRunObligation>) -> bool,
    ) -> bool {
        if pending
            .and_then(acquisition)
            .is_some_and(|(_, scopes)| scopes.contains(&branch))
        {
            return true;
        }
        let mut prefix_proven = true;
        let mut changed = BTreeMap::new();
        for frame in staged {
            prefix_proven = prefix_proven && committed(frame);
            if prefix_proven && let Some(subject) = release(frame.record()) {
                changed.insert(subject, false);
                continue;
            }
            let Some((subject, scopes)) = acquisition(frame) else {
                continue;
            };
            if !scopes.contains(&branch) {
                continue;
            }
            if !prefix_proven {
                return true;
            }
            let open = match frame.record() {
                QueryObligationRecord::ManagedRun(QueryManagedRunRecord::Retain(run)) => {
                    !run_released(run.identity, Some(run))
                }
                _ => true,
            };
            changed.insert(subject, open);
        }
        changed.values().any(|open| *open)
            || self.open.get(&branch).is_some_and(|subjects| {
                subjects.iter().any(|subject| {
                    !changed.contains_key(subject)
                        && match subject {
                            Subject::ManagedRun(identity) => !run_released(*identity, None),
                            _ => true,
                        }
                })
            })
    }

    pub(super) fn owns_original(
        &self,
        identity: ProgramSupportObligationIdentity,
        branch: DurableProductBranchIncarnation,
        pending: Option<&QueryObligationFrame>,
    ) -> bool {
        let subject = Subject::OriginalOperation(identity);
        let held = |scopes: &[DurableProductBranchIncarnation]| scopes.contains(&branch);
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

    fn retain(&mut self, subject: Subject, mut scopes: Vec<DurableProductBranchIncarnation>) {
        if self.scopes.contains_key(&subject) {
            return;
        }
        scopes.sort_unstable();
        scopes.dedup();
        for scope in &scopes {
            self.open.entry(*scope).or_default().insert(subject);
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

fn acquisition(
    frame: &QueryObligationFrame,
) -> Option<(Subject, Vec<DurableProductBranchIncarnation>)> {
    use QueryObligationRecord as Record;
    let explicit = frame.branch;
    let (subject, scopes) = match frame.record() {
        Record::OriginalOperation(QueryOriginalOperationRecord::Retain(row)) => {
            (Subject::OriginalOperation(row.identity), vec![explicit?])
        }
        Record::Resource(QueryResourceRecord::Retain(row)) => (
            Subject::Acquisition(row.identity.acquire_position()),
            vec![explicit?],
        ),
        Record::ConditionalDecision(QueryConditionalDecisionRecord::Retain(row)) => {
            (Subject::Conditional(row.key), vec![row.product])
        }
        Record::Adoption(QueryAdoptionRecord::RetainBranch(row)) => (
            Subject::BranchAdoption(row.attempt),
            vec![DurableProductBranchIncarnation::from_recorded(
                row.attempt.owner(),
                row.lifecycle,
            )],
        ),
        Record::Adoption(QueryAdoptionRecord::RetainStopped(row)) => (
            Subject::StoppedAdoption(row.attempt),
            row.remaining
                .iter()
                .map(|(_, lifecycle, _)| {
                    DurableProductBranchIncarnation::from_recorded(row.attempt.owner(), *lifecycle)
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
        Record::ManagedCleanup(
            QueryManagedCleanupRecord::Released { identity, .. }
            | QueryManagedCleanupRecord::Discharge { identity },
        ) => identity.acquire_position(),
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
    use worth_foundational::facade::{
        DurableWorldOwnerIdentity, ManagedCleanupObligationIdentity, WorldOwnerSlotIdentity,
    };
    use worth_query_execution_foundation::facade::domain_computation::managed_run_vocabulary::{
        WorthQueryManagedRunCleanupDisposition, WorthQueryManagedRunCleanupFailureKind,
        WorthQueryManagedRunTerminalKind, WorthQueryMutationCleanupFailureKind,
    };

    #[test]
    fn managed_cleanup_release_ends_branch_custody() {
        let home = HomeIdentity::from_observed_bytes([23; 16]).unwrap();
        let owner = DurableWorldOwnerIdentity::from_recorded(
            home,
            WorldOwnerSlotIdentity::from_recorded(1),
        );
        let branch = DurableProductBranchIncarnation::from_recorded(owner, 2);
        let identity = ManagedCleanupObligationIdentity::from_recorded(home, NonZeroU64::MIN);
        let mut ledger = QueryObligationLedger::empty(home);
        let mut generations = QueryObligationPublicationGenerations::from_journal(&ledger);
        let retained = ledger
            .prepare_scoped(
                QueryManagedCleanupRecord::Retain(QueryManagedCleanupObligation {
                    identity,
                    run: "original-run".into(),
                    failure: WorthQueryMutationCleanupFailureKind::Native(
                        WorthQueryManagedRunCleanupFailureKind::ProviderMemoryRetained,
                    ),
                    original: None,
                    release: None,
                    cold_release: None,
                })
                .into(),
                Some(branch),
                &mut generations,
            )
            .unwrap();
        ledger.readmit(retained).unwrap();
        let release = ledger
            .prepare(
                QueryManagedCleanupRecord::Released {
                    identity,
                    release: QueryManagedCleanupRelease {
                        terminal: WorthQueryManagedRunTerminalKind::Failed,
                        disposition: WorthQueryManagedRunCleanupDisposition::CleanupComplete,
                    },
                },
                &mut generations,
            )
            .unwrap();
        assert!(ledger.has_open_branch_obligations(
            branch,
            Some(&release),
            &[],
            |_| false,
            |_| false,
        ));
        let staged = std::slice::from_ref(&release);
        assert!(ledger.has_open_branch_obligations(branch, None, staged, |_| false, |_| false,));
        assert!(!ledger.has_open_branch_obligations(branch, None, staged, |_| true, |_| false,));
        ledger.readmit(release).unwrap();
        assert!(!ledger.has_open_branch_obligations(branch, None, &[], |_| false, |_| false,));
    }
}
