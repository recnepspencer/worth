//! World subjects staged to ride in the Home's next WAL member, and the World
//! occurrence that follows a Relational canonical commit into its member.
//!
//! Each staged subject keeps its Store ticket; observing the same subject
//! again answers the ticket's real fate, publishing what is staged when the
//! ticket is still waiting. An occurrence that committed with its canonical
//! commit keeps that member's real entry receipt for the same observation.
use super::ApplicationWorldMedium;
use sha2::{Digest, Sha256};
use std::sync::{Arc, Mutex};
use worth_foundational::facade::WorldDurableJournal;
use worth_foundational_identities::facade::CanonicalDigestId;
use worth_runtime_world::facade::{
    WorldDurableArtifact, WorldDurableMediumDenial as Denial, WorldOccurrenceFollower,
    WorldOccurrenceFollowerFate, WorldOccurrenceFollowerScope, WorldPublicationCompletion,
    WorldPublicationObservation, WorldRelationalCommitEvidence,
};
use worth_store::physical_runtime::*;
use worth_store_ordered_journal::facade::OrderedJournalName;

/// Retained subjects; terminal ones beyond this are pruned oldest first.
const RETAINED_SUBJECTS: usize = 64;

#[derive(Default)]
pub(crate) struct WorldStagedSubjects {
    subjects: Mutex<Vec<StagedSubject>>,
}

struct StagedSubject {
    journal: WorldDurableJournal,
    digest: [u8; 32],
    bytes: u64,
    fate: SubjectFate,
}

enum SubjectFate {
    Staged(OrderedJournalStagedTicket),
    Committed(OrderedJournalEntry),
}

fn key(subject: &WorldDurableArtifact) -> (WorldDurableJournal, [u8; 32], u64) {
    (
        subject.journal(),
        Sha256::digest(subject.as_bytes()).into(),
        subject.as_bytes().len() as u64,
    )
}

impl WorldStagedSubjects {
    fn lock(&self) -> std::sync::MutexGuard<'_, Vec<StagedSubject>> {
        self.subjects.lock().unwrap_or_else(|p| p.into_inner())
    }
    fn insert(&self, subject: StagedSubject) {
        let mut subjects = self.lock();
        if subjects.len() >= RETAINED_SUBJECTS {
            if let Some(index) = subjects.iter().position(|retained| match &retained.fate {
                SubjectFate::Staged(ticket) => ticket.fate() != OrderedJournalStagedFate::Staged,
                SubjectFate::Committed(_) => true,
            }) {
                subjects.remove(index);
            }
        }
        subjects.push(subject);
    }
    /// Whether any retained subject still waits in the Home's stage.
    pub(super) fn unsettled(&self) -> bool {
        self.lock().iter().any(|retained| match &retained.fate {
            SubjectFate::Staged(ticket) => ticket.fate() == OrderedJournalStagedFate::Staged,
            SubjectFate::Committed(_) => false,
        })
    }
    fn take(&self, subject: &WorldDurableArtifact) -> Option<StagedSubject> {
        let (journal, digest, bytes) = key(subject);
        let mut subjects = self.lock();
        let index = subjects.iter().position(|retained| {
            retained.journal == journal && retained.digest == digest && retained.bytes == bytes
        })?;
        Some(subjects.remove(index))
    }
}

pub(super) fn committed(
    journal: WorldDurableJournal,
    entry: OrderedJournalEntry,
) -> WorldPublicationObservation {
    match std::num::NonZeroU64::new(entry.position()) {
        Some(position) => {
            WorldPublicationObservation::Finished(WorldPublicationCompletion::committed(
                journal,
                position,
                CanonicalDigestId::new(entry.payload_sha256()),
            ))
        }
        None => WorldPublicationObservation::Finished(WorldPublicationCompletion::indeterminate(
            Denial::PublicationUnresolved,
        )),
    }
}

/// Stages `subject` at its journal's next position. An ordinary submission
/// can publish separately when staging is unavailable. A required successor
/// pin refuses to open an attempt that cannot travel with its mutation.
pub(super) fn stage(
    medium: &ApplicationWorldMedium,
    subject: &WorldDurableArtifact,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
) -> WorldPublicationObservation {
    let serving = medium.serving();
    if serving
        .as_ref()
        .is_ok_and(|serving| super::publication::requires_led_publication(serving, subject))
    {
        return super::publication::publish(medium, subject, execution);
    }
    let required = serving
        .as_ref()
        .is_ok_and(|serving| serving.requires_successor_root_pin());
    let unstaged = || {
        if required {
            WorldPublicationObservation::Finished(WorldPublicationCompletion::proven_no_effect(
                Denial::Unavailable,
            ))
        } else {
            super::publication::publish(medium, subject, execution)
        }
    };
    if medium.publications.has_pending_task(subject.journal()) {
        return unstaged();
    }
    let staged = (|| {
        let serving = serving.ok()?;
        let journal = serving
            .ordered_journal(OrderedJournalName::new(subject.journal().name()).ok()?)
            .ok()?;
        let position = journal.next_staged_position().ok()?;
        let input =
            crate::frame_encoding::encode_home_frame(subject.as_bytes().len(), execution, |out| {
                out.extend_from_slice(subject.as_bytes())
            })
            .ok()?;
        let milliseconds = crate::deadline::milliseconds(execution, 120_000).ok()?;
        let deadline = PhysicalMutationDeadline::after_milliseconds(milliseconds)?;
        let mut publication =
            OrderedJournalPublication::new(position, input.bytes, medium.placement, deadline);
        if let Some(memory) = input.memory {
            publication = publication.with_input_memory(memory);
        }
        journal.stage(publication).ok()
    })();
    let Some(ticket) = staged else {
        return unstaged();
    };
    let (journal, digest, bytes) = key(subject);
    medium.staged.insert(StagedSubject {
        journal,
        digest,
        bytes,
        fate: SubjectFate::Staged(ticket),
    });
    WorldPublicationObservation::Staged
}

/// The real fate of a staged or follower-committed subject, publishing what
/// is staged when its ticket still waits. `None` for any other subject.
pub(super) fn observe(
    medium: &ApplicationWorldMedium,
    subject: &WorldDurableArtifact,
) -> Option<WorldPublicationObservation> {
    let retained = medium.staged.take(subject)?;
    let ticket = match retained.fate {
        SubjectFate::Committed(entry) => return Some(committed(retained.journal, entry)),
        SubjectFate::Staged(ticket) => ticket,
    };
    let serving = medium.serving();
    if serving
        .as_ref()
        .is_ok_and(|serving| super::publication::requires_led_publication(serving, subject))
    {
        return Some(WorldPublicationObservation::Finished(
            if withdraw_ticket(&ticket, serving.as_deref().ok()) {
                WorldPublicationCompletion::proven_no_effect(Denial::PublicationBusy)
            } else {
                medium.staged.insert(StagedSubject {
                    fate: SubjectFate::Staged(ticket),
                    ..retained
                });
                WorldPublicationCompletion::indeterminate(Denial::PublicationUnresolved)
            },
        ));
    }
    let fate = match serving {
        Ok(serving) => ticket.settle(&serving),
        // A retired medium cannot publish what is staged; the Home's close
        // drain decides it, and recovery answers it to World.
        Err(Denial::Unavailable) if ticket.fate() == OrderedJournalStagedFate::Staged => {
            return Some(WorldPublicationObservation::Finished(
                WorldPublicationCompletion::indeterminate(Denial::PublicationUnresolved),
            ))
        }
        Err(_) => ticket.fate(),
    };
    Some(match fate {
        OrderedJournalStagedFate::Committed(entry) => committed(retained.journal, entry),
        OrderedJournalStagedFate::ProvenNoEffect | OrderedJournalStagedFate::Withdrawn => {
            WorldPublicationObservation::Finished(WorldPublicationCompletion::proven_no_effect(
                Denial::Unavailable,
            ))
        }
        OrderedJournalStagedFate::Staged => {
            medium.staged.insert(StagedSubject {
                fate: SubjectFate::Staged(ticket),
                ..retained
            });
            WorldPublicationObservation::Pending
        }
        _ => WorldPublicationObservation::Finished(WorldPublicationCompletion::indeterminate(
            Denial::PublicationUnresolved,
        )),
    })
}

/// Withdraws a staged subject before any publication.
pub(super) fn withdraw(medium: &ApplicationWorldMedium, subject: &WorldDurableArtifact) -> bool {
    let Some(retained) = medium.staged.take(subject) else {
        return false;
    };
    let withdrawn = match &retained.fate {
        SubjectFate::Staged(ticket) => withdraw_ticket(ticket, medium.serving().ok().as_deref()),
        SubjectFate::Committed(_) => false,
    };
    if !withdrawn {
        medium.staged.insert(retained);
    }
    withdrawn
}

/// Whether a staged ticket left the Home's stage without effect. One whose
/// carrying member was proven to have had no effect is withdrawn already:
/// nothing of it is durable and its ticket can no longer publish it.
fn withdraw_ticket(
    ticket: &OrderedJournalStagedTicket,
    serving: Option<&ServingPhysicalRuntime>,
) -> bool {
    match ticket.fate() {
        OrderedJournalStagedFate::Staged => serving.is_some_and(|serving| ticket.withdraw(serving)),
        OrderedJournalStagedFate::ProvenNoEffect | OrderedJournalStagedFate::Withdrawn => true,
        _ => false,
    }
}

#[cfg(test)]
#[path = "staging_tests.rs"]
mod tests;

/// Offers World's occurrence during one Relational leg.
pub(super) fn scope_follower(
    medium: &ApplicationWorldMedium,
    world: Arc<dyn WorldOccurrenceFollower>,
) -> Option<WorldOccurrenceFollowerScope> {
    let serving = medium.serving().ok()?;
    let follower = Arc::new(OccurrenceFollower {
        world,
        staged: medium.staged.clone(),
    });
    let scope = serving
        .scope_journal_follower(OrderedJournalName::relational_canonical_commits(), follower);
    Some(WorldOccurrenceFollowerScope::new(move || drop(scope)))
}

struct OccurrenceFollower {
    world: Arc<dyn WorldOccurrenceFollower>,
    staged: Arc<WorldStagedSubjects>,
}

impl OrderedJournalFollower for OccurrenceFollower {
    fn is_mandatory(&self) -> bool {
        self.world.is_mandatory()
    }

    fn follow(
        &self,
        lead: &OrderedJournalLead,
    ) -> Result<Vec<(OrderedJournalName, Vec<u8>)>, OrderedJournalFollowerRefusal> {
        let refused = |detail: String| OrderedJournalFollowerRefusal { detail };
        let subject = self
            .world
            .occurrence(WorldRelationalCommitEvidence {
                commit: lead.owner_identity,
                position: lead.position,
                digest: lead.owner_digest,
            })
            .map_err(|denial| refused(format!("{denial:?}")))?;
        let journal = OrderedJournalName::new(subject.journal().name())
            .map_err(|denial| refused(format!("{denial:?}")))?;
        let mut entries = vec![(journal, subject.as_bytes().to_vec())];
        if let Some(head_move) = self.world.head_move() {
            entries.push(super::head_move_follower::entry(head_move.as_ref()));
        }
        Ok(entries)
    }

    fn settle(&self, fate: OrderedJournalFollowerFate) {
        let world = match fate {
            OrderedJournalFollowerFate::Committed(entries) => {
                for (journal, entry) in entries {
                    if journal == OrderedJournalName::physical_root_pins()
                        || journal.as_str() == crate::registry::GLOBAL_REACHABILITY_JOURNAL
                    {
                        continue;
                    }
                    self.staged.insert(StagedSubject {
                        journal: WorldDurableJournal::Occurrences,
                        digest: entry.payload_sha256(),
                        bytes: entry.payload_bytes(),
                        fate: SubjectFate::Committed(entry),
                    });
                }
                WorldOccurrenceFollowerFate::Committed
            }
            OrderedJournalFollowerFate::Declined => WorldOccurrenceFollowerFate::Declined,
            OrderedJournalFollowerFate::ProvenNoEffect => {
                WorldOccurrenceFollowerFate::ProvenNoEffect
            }
            _ => WorldOccurrenceFollowerFate::Unresolved,
        };
        self.world.settle(world);
    }
}
