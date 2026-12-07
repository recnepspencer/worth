//! Several ordered journals' successor entries published as one durable root
//! decision: one record per journal, one anchor advance per journal, one WAL
//! member and one WAL barrier. Every entry commits or none does.
//!
//! A bundle stages consecutive entries per journal. A journal's first staged
//! entry is admitted at publication exactly as a single publication would be
//! (the journal's next position, or the identical durable entry); each later
//! entry of that journal follows it in the same record batch, naming its
//! in-batch predecessor by batch ordinal, and the journal's one anchor
//! advances past all of them. Its idempotency material binds the sorted
//! `(journal, position, payload digest)` set, so an exact retry in one
//! runtime incarnation resolves to the original attempt.
use super::super::*;
use crate::physical_runtime::{durability::WalCommitRequirement, AchievedDurability};
use sha2::{Digest, Sha256};
use worth_store_physical_format::MAXIMUM_BATCH_RECORD_ANCHOR_ADVANCES;

mod disposition;
pub(in crate::physical_runtime::ordered_journal) mod plan;
pub(in crate::physical_runtime::ordered_journal) mod publish;

/// Entries staged for one durable publication.
pub struct OrderedJournalBundle<'runtime> {
    pub(super) runtime: &'runtime ServingPhysicalRuntime,
    pub(super) entries: Vec<(OrderedJournalName, OrderedJournalPublication)>,
    pub(super) durability: WalCommitRequirement,
}

/// Why an entry could not be staged. Staging has no effect.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum OrderedJournalBundleDenial {
    /// The Home does not declare this journal.
    Unregistered,
    /// The bundle holds an entry of this journal whose successor is not this
    /// position.
    NonConsecutivePosition {
        staged: u64,
        requested: u64,
    },
    /// Position zero names no entry.
    InvalidPosition,
    EmptyPayload,
    /// One bundle advances at most this many journals.
    TooManyJournals {
        maximum: usize,
    },
    /// One bundle holds at most this many entries.
    TooManyEntries {
        maximum: usize,
    },
    /// Every entry of one root decision uses one placement policy.
    PlacementMismatch,
}

/// The durable answer of a bundle, one receipt per staged entry in staging
/// order and the crash class the one WAL member achieved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrderedJournalBundlePublished {
    pub(super) entries: Vec<(OrderedJournalName, OrderedJournalPublished)>,
    pub(super) achieved: Option<AchievedDurability>,
}

impl OrderedJournalBundlePublished {
    /// Receipts in staging order.
    pub fn entries(&self) -> &[(OrderedJournalName, OrderedJournalPublished)] {
        &self.entries
    }
    /// The first receipt of `journal` in staging order.
    pub fn entry(&self, journal: OrderedJournalName) -> Option<OrderedJournalPublished> {
        self.entries
            .iter()
            .find(|(name, _)| *name == journal)
            .map(|(_, published)| *published)
    }
    /// `None` when every entry was already durable and nothing was written.
    pub const fn achieved_durability(&self) -> Option<AchievedDurability> {
        self.achieved
    }
}

/// A bundle that did not report every entry durable.
///
/// Only `Indeterminate`, `UnresolvedDuplicate`, `CompletedWithoutRecords` and
/// a `CohortLeaderLost` whose effect is possible may have had an effect;
/// each leaves every staged journal unresolved until recovery establishes
/// its fate. Every other failure is proven to have no effect on any staged
/// journal.
#[non_exhaustive]
pub enum OrderedJournalBundleFailure {
    Empty,
    /// A provisional chunk failed before the journal manifest was submitted.
    ChunkWrite(Box<OrderedJournalPublicationFailure>),
    /// Store could not reclaim WAL for further provisional chunks.
    ChunkCheckpoint,
    /// One journal refused its entry before any effect.
    Journal {
        journal: OrderedJournalName,
        failure: OrderedJournalPublicationFailure,
    },
    /// Some staged entries are already durable and others are not; they did
    /// not commit together, so this bundle is not their retry. No effect.
    PartiallyCommitted {
        journal: OrderedJournalName,
    },
    /// The Home journal writer stayed busy through the bundle's deadline.
    WriterBusy,
    OriginalRequestStopped(worth_execution::MapKernelStop),
    Batch(crate::physical_runtime::RecordAppendDenial),
    Idempotency(PhysicalMutationIdempotencyIssuanceDenial),
    Preparation(PhysicalMutationPreparationRefusal),
    ProvenNoEffect(crate::physical_runtime::ProvenNoEffectPhysicalMutation),
    Indeterminate(crate::physical_runtime::IndeterminatePhysicalMutation),
    UnresolvedDuplicate,
    CompletedWithoutRecords,
    /// A led publication's entry could not join its bundle. No effect.
    Staging(OrderedJournalBundleDenial),
    /// The lead's follower refused the lead before any effect.
    FollowerRefused {
        detail: String,
    },
    /// Entries staged ahead of a led publication were not published, so the
    /// lead, which follows them in WAL order, was not written either.
    StagedPredecessor,
    /// The WAL group commit leader carrying this bundle unwound before
    /// delivering its answer. With `effect_possible` the cohort's shared
    /// WAL member may be durable and every staged journal stays unresolved.
    CohortLeaderLost {
        effect_possible: bool,
    },
}

impl OrderedJournalBundleFailure {
    /// True when no staged journal can have changed.
    pub fn proven_no_effect(&self) -> bool {
        !matches!(
            self,
            Self::Indeterminate(_)
                | Self::UnresolvedDuplicate
                | Self::CompletedWithoutRecords
                | Self::CohortLeaderLost {
                    effect_possible: true
                }
        )
    }
}

impl std::fmt::Debug for OrderedJournalBundleFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Empty => f.write_str("Empty"),
            Self::ChunkWrite(cause) => f.debug_tuple("ChunkWrite").field(cause).finish(),
            Self::ChunkCheckpoint => f.write_str("ChunkCheckpoint"),
            Self::Journal { journal, failure } => f
                .debug_struct("Journal")
                .field("journal", journal)
                .field("failure", failure)
                .finish(),
            Self::PartiallyCommitted { journal } => f
                .debug_struct("PartiallyCommitted")
                .field("journal", journal)
                .finish(),
            Self::WriterBusy => f.write_str("WriterBusy"),
            Self::OriginalRequestStopped(stop) => {
                f.debug_tuple("OriginalRequestStopped").field(stop).finish()
            }
            Self::Batch(denial) => f.debug_tuple("Batch").field(denial).finish(),
            Self::Idempotency(_) => f.write_str("Idempotency"),
            Self::Preparation(_) => f.write_str("Preparation"),
            Self::ProvenNoEffect(fate) => f
                .debug_struct("ProvenNoEffect")
                .field("cause", &fate.cause())
                .finish(),
            Self::Indeterminate(fate) => f
                .debug_struct("Indeterminate")
                .field("stage", &fate.stage())
                .finish(),
            Self::UnresolvedDuplicate => f.write_str("UnresolvedDuplicate"),
            Self::CompletedWithoutRecords => f.write_str("CompletedWithoutRecords"),
            Self::Staging(denial) => f.debug_tuple("Staging").field(denial).finish(),
            Self::FollowerRefused { detail } => f
                .debug_struct("FollowerRefused")
                .field("detail", detail)
                .finish(),
            Self::StagedPredecessor => f.write_str("StagedPredecessor"),
            Self::CohortLeaderLost { effect_possible } => f
                .debug_struct("CohortLeaderLost")
                .field("effect_possible", effect_possible)
                .finish(),
        }
    }
}

impl ServingPhysicalRuntime {
    /// An empty bundle of this Home's ordered journals.
    pub fn ordered_journal_bundle(&self) -> OrderedJournalBundle<'_> {
        OrderedJournalBundle {
            runtime: self,
            entries: Vec::new(),
            durability: WalCommitRequirement::StoreDefault,
        }
    }
}

impl OrderedJournalBundle<'_> {
    /// Require full WAL synchronization if this bundle writes. Every new
    /// publication sharing its WAL member receives the same full barrier.
    pub fn requiring_full_sync(mut self) -> Self {
        self.durability = WalCommitRequirement::FullSync;
        self
    }

    /// Stages `publication` as `journal`'s entry.
    pub fn stage(
        &mut self,
        journal: OrderedJournalName,
        publication: OrderedJournalPublication,
    ) -> Result<(), OrderedJournalBundleDenial> {
        self.check_stage(journal, &publication)?;
        self.entries.push((journal, publication));
        Ok(())
    }

    /// Whether `publication` could be staged next as `journal`'s entry.
    pub(in crate::physical_runtime::ordered_journal) fn check_stage(
        &self,
        journal: OrderedJournalName,
        publication: &OrderedJournalPublication,
    ) -> Result<(), OrderedJournalBundleDenial> {
        use OrderedJournalBundleDenial as Denial;
        if !self.runtime.journal_registry().contains(journal) {
            return Err(Denial::Unregistered);
        }
        if publication.position == 0 {
            return Err(Denial::InvalidPosition);
        }
        if publication.payload.is_empty() {
            return Err(Denial::EmptyPayload);
        }
        if self.entries.len() == MAXIMUM_BUNDLE_ENTRIES {
            return Err(Denial::TooManyEntries {
                maximum: MAXIMUM_BUNDLE_ENTRIES,
            });
        }
        let staged = self
            .entries
            .iter()
            .rev()
            .find(|(name, _)| *name == journal)
            .map(|(_, staged)| staged.position);
        match staged {
            Some(staged) if staged.checked_add(1) != Some(publication.position) => {
                return Err(Denial::NonConsecutivePosition {
                    staged,
                    requested: publication.position,
                })
            }
            Some(_) => {}
            None if self.journals_staged() == MAXIMUM_BATCH_RECORD_ANCHOR_ADVANCES => {
                return Err(Denial::TooManyJournals {
                    maximum: MAXIMUM_BATCH_RECORD_ANCHOR_ADVANCES,
                })
            }
            None => {}
        }
        if self
            .entries
            .first()
            .is_some_and(|(_, first)| first.placement != publication.placement)
        {
            return Err(Denial::PlacementMismatch);
        }
        Ok(())
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }
    /// The staged entries, returned unpublished.
    pub(in crate::physical_runtime::ordered_journal) fn into_entries(
        self,
    ) -> Vec<(OrderedJournalName, OrderedJournalPublication)> {
        self.entries
    }
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
    /// Owner payload bytes staged so far, for the caller's batch capacity.
    pub fn staged_payload_bytes(&self) -> u64 {
        self.entries
            .iter()
            .map(|(_, publication)| publication.payload.len() as u64)
            .sum()
    }
    /// Distinct journals staged so far.
    pub fn journals_staged(&self) -> usize {
        let mut names: Vec<_> = self.entries.iter().map(|(name, _)| *name).collect();
        names.sort_unstable();
        names.dedup();
        names.len()
    }
}

/// The most entries one bundle stages: a bound on one record batch's frames.
pub const MAXIMUM_BUNDLE_ENTRIES: usize = 64;

/// Idempotency material of one bundle, domain-separated from a single
/// journal publication's: the sorted `(journal, position, digest)` set.
pub(super) fn bundle_material(entries: &[(OrderedJournalName, u64, [u8; 32])]) -> [u8; 32] {
    let mut sorted = entries.to_vec();
    sorted.sort_unstable_by_key(|(name, position, _)| (*name, *position));
    let mut sha = Sha256::new();
    sha.update(b"worth.store.ordered-journal.bundle.v1");
    sha.update((sorted.len() as u64).to_le_bytes());
    for (journal, position, digest) in sorted {
        sha.update([journal.as_str().len() as u8]);
        sha.update(journal.as_str().as_bytes());
        sha.update(position.to_le_bytes());
        sha.update(digest);
    }
    sha.finalize().into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundle_material_is_invariant_across_staging_interleavings() {
        let a = OrderedJournalName::new("court.a").unwrap();
        let b = OrderedJournalName::new("court.b").unwrap();
        let m1 = bundle_material(&[(a, 1, [1; 32]), (b, 1, [3; 32]), (a, 2, [2; 32])]);
        let m2 = bundle_material(&[(a, 1, [1; 32]), (a, 2, [2; 32]), (b, 1, [3; 32])]);
        let m3 = bundle_material(&[(b, 1, [3; 32]), (a, 2, [2; 32]), (a, 1, [1; 32])]);
        assert_eq!(m1, m2);
        assert_eq!(m1, m3);
        let different = bundle_material(&[(a, 1, [1; 32]), (a, 2, [9; 32]), (b, 1, [3; 32])]);
        assert_ne!(m1, different);
    }

    #[test]
    fn unresolved_state_retains_full_multi_entry_position_range() {
        let mut state = OrderedJournalState::default();
        let j = OrderedJournalName::new("court.a").unwrap();
        state.mark_unresolved_position(j, 4);
        state.mark_unresolved_position(j, 5);
        assert_eq!(state.unresolved_first(j), Some(4));
        let range = state.unresolved.get(&j).expect("unresolved range");
        assert!(range.contains(&4));
        assert!(range.contains(&5));
        assert!(!range.contains(&3));
        assert!(!range.contains(&6));
    }
}
