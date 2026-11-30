//! What an earlier copy left for the next arena evacuation pass.
//!
//! A copy writes its destination into a staging range before any root names
//! it. When that range lies in an arena no root has published yet, the arena
//! file exists only because of the copy: resolving the copy as cancelled
//! would leave a file no claim explains, which reopen refuses. Such a copy is
//! therefore finished when it is still live (its session resumes), and held
//! when it is not (its unresolved claim keeps reopen admissible); every other
//! obligation is settled by cancellation or finalization.

use super::super::{PhysicalRecordSubmission, RecordPublicationDirector};
use super::advance::PhysicalExtentCopyPhase;
use super::session::CopyProducer;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::physical_runtime) enum ExtentCopyResidue {
    /// No copy holds the single copy obligation.
    None,
    /// A live evacuation copy an earlier pass stopped: resume it from `phase`.
    Resume(PhysicalExtentCopyPhase),
    /// An abandoned or recovered copy whose destination arena is published
    /// (or that never wrote one, or whose root already published it): cancel
    /// or finalize it before starting another.
    Settle,
    /// An abandoned or recovered copy staged in a never-published arena.
    Held,
    /// A live blob-movement copy owns the obligation.
    Busy,
}

impl PhysicalRecordSubmission {
    pub(in crate::physical_runtime) fn extent_copy_residue(&self) -> ExtentCopyResidue {
        self.director
            .upgrade()
            .map_or(ExtentCopyResidue::None, |director| director.extent_copy_residue())
    }

    /// Parks or cancels a failed arena-evacuation copy without ever appending
    /// `Kind::Cancelled` for an intent staged in a never-published arena.
    pub(in crate::physical_runtime) fn abandon_evacuation_copy(&self) {
        if let Some(director) = self.director.upgrade() {
            director.abandon_evacuation_copy();
        }
    }
}

impl RecordPublicationDirector {
    fn abandon_evacuation_copy(&self) {
        let published_arenas = self.root_owner.snapshot().1.next_arena();
        let should_cancel = {
            let mut session = self.extent_copy.lock().unwrap_or_else(|e| e.into_inner());
            if !session
                .as_ref()
                .is_some_and(|copy| copy.producer == CopyProducer::ArenaEvacuation)
            {
                return;
            }
            let slot = self
                .copy_obligation
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let Some(obligation) = slot.as_ref() else {
                *session = None;
                return;
            };
            let state = obligation.lock().unwrap_or_else(|e| e.into_inner());
            let staged_arena = state
                .intent
                .map(|(intent, _, _)| intent.destination().arena_range().arena().get());
            match classify(
                staged_arena,
                state.publication_lsn.is_some() || state.published_root.is_some(),
                published_arenas,
            ) {
                ExtentCopyResidue::Held => {
                    // Drop only the live session so the unresolved claim stays
                    // in `copy_obligation` without writing `Kind::Cancelled`.
                    *session = None;
                    false
                }
                _ => true,
            }
        };
        if should_cancel {
            let _ = self.cancel_extent_copy();
        }
    }

    fn extent_copy_residue(&self) -> ExtentCopyResidue {
        let published_arenas = self.root_owner.snapshot().1.next_arena();
        let session = self.extent_copy.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(copy) = session.as_ref() {
            return match copy.producer {
                CopyProducer::BlobMovement => ExtentCopyResidue::Busy,
                CopyProducer::ArenaEvacuation => ExtentCopyResidue::Resume(copy.progress().phase),
            };
        }
        let slot = self
            .copy_obligation
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let Some(obligation) = slot.as_ref() else {
            return ExtentCopyResidue::None;
        };
        let state = obligation.lock().unwrap_or_else(|e| e.into_inner());
        let staged_arena = state
            .intent
            .map(|(intent, _, _)| intent.destination().arena_range().arena().get());
        classify(
            staged_arena,
            state.publication_lsn.is_some() || state.published_root.is_some(),
            published_arenas,
        )
    }
}

/// An obligation with no live session: held only when its staged
/// destination lies in an arena at or past the first unpublished one and no
/// root has published the copy.
fn classify(staged_arena: Option<u64>, published: bool, published_arenas: u64) -> ExtentCopyResidue {
    match staged_arena {
        Some(arena) if !published && arena >= published_arenas => ExtentCopyResidue::Held,
        _ => ExtentCopyResidue::Settle,
    }
}

#[cfg(test)]
mod tests {
    use super::{classify, ExtentCopyResidue};

    #[test]
    fn only_an_unpublished_copy_staged_in_a_never_published_arena_is_held() {
        // Published arenas are 1..=2 (the next arena is 3).
        assert_eq!(classify(Some(3), false, 3), ExtentCopyResidue::Held);
        assert_eq!(classify(Some(2), false, 3), ExtentCopyResidue::Settle);
        assert_eq!(classify(Some(3), true, 3), ExtentCopyResidue::Settle);
        assert_eq!(classify(None, false, 3), ExtentCopyResidue::Settle);
    }
}
