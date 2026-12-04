//! Index open work by its owning branch occurrence as the journal is admitted.
use super::*;
use std::collections::BTreeSet;
use subject::{acquisition, release, Subject};

mod subject;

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
    ) -> bool {
        if pending
            .and_then(acquisition)
            .is_some_and(|(_, scopes)| scopes.contains(&branch))
        {
            return true;
        }
        let Some(changed) = staged_changes(branch, staged, committed) else {
            return true;
        };
        changed.values().any(|open| *open)
            || self.open.get(&branch).is_some_and(|subjects| {
                subjects
                    .iter()
                    .any(|subject| !changed.contains_key(subject))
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

/// The subjects of `branch` the staged frames change: released through the
/// proven prefix, acquired by any frame. `None` while an unproven acquisition
/// keeps the occurrence fenced.
fn staged_changes(
    branch: DurableProductBranchIncarnation,
    staged: &[QueryObligationFrame],
    committed: impl Fn(&QueryObligationFrame) -> bool,
) -> Option<BTreeMap<Subject, bool>> {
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
            return None;
        }
        changed.insert(subject, true);
    }
    Some(changed)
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

#[cfg(test)]
mod tests;
