//! Which branch-scoped subject an obligation record acquires or releases,
//! and which managed runs staged frames report released.
use super::*;
use std::num::NonZeroU64;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(super) enum Subject {
    Acquisition(NonZeroU64),
    OriginalOperation(ProgramSupportObligationIdentity),
    ManagedRun(ManagedRunObligationIdentity),
    Conditional([u8; 32]),
    BranchAdoption(DurableCompositePublicationAttemptIdentity),
    StoppedAdoption(DurableCompositePublicationAttemptIdentity),
}

pub(super) fn acquisition(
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

pub(super) fn release(record: &QueryObligationRecord) -> Option<Subject> {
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

/// Managed runs whose live owner reported their release in a staged frame,
/// which outlives that owner until a WAL member carries it: a handoff whose
/// posture released the run's resources, or the discharge of a clean run.
/// Any durable admission publishes the staged frames before its own.
pub(super) fn reported_releases(
    staged: &[QueryObligationFrame],
) -> BTreeSet<ManagedRunObligationIdentity> {
    staged
        .iter()
        .filter_map(|frame| match frame.record() {
            QueryObligationRecord::ManagedRun(QueryManagedRunRecord::Handoff {
                identity,
                posture,
                ..
            }) if posture.resources_released() => Some(*identity),
            QueryObligationRecord::ManagedRun(QueryManagedRunRecord::Discharge { identity }) => {
                Some(*identity)
            }
            _ => None,
        })
        .collect()
}
