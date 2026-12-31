//! The authority one request answers under, and whether an answer kept from
//! before may still be handed over under it.

use std::collections::BTreeSet;
use std::sync::Arc;

use worth_authz::Rights;
use worth_home::ReleaseFence;
use worth_id::{CommitId, EntityId, ScopeKey};
use worth_relational::{ReadView, ReadingKey};

use crate::home::{head_decides, DisclosureFingerprint, Pinned};
use crate::Error;
use worth_query_runtime::{Cached, Witness};

/// The posture and view one request is answered under.
#[derive(Clone)]
pub(super) struct MemoDisclosure {
    pub(super) posture: DisclosureFingerprint,
    pub(super) view: Arc<ReadView>,
}

impl MemoDisclosure {
    pub(super) fn capture(pinned: &Pinned) -> Result<Self, Error> {
        let (posture, view) = pinned.disclosed()?;
        Ok(Self { posture, view })
    }

    pub(super) fn key(&self, identity: [u8; 32]) -> ReadingKey {
        ReadingKey::new(identity, self.posture.bytes(), &self.view)
    }

    /// An answer found valid here may leave out a row that only the head
    /// hides, so it must not be stored as an answer at this commit.
    pub(super) fn fenced_by_another(&self) -> bool {
        head_decides(&self.view)
    }

    pub(super) fn same_view(&self, other: &Self) -> bool {
        self.posture == other.posture && Arc::ptr_eq(&self.view, &other.view)
    }

    /// The commit whose rows these are. A merge candidate carries the id of
    /// the target head it replaces, so here it is named apart: nothing
    /// published at that head was computed on these rows.
    pub(super) fn commit(&self) -> CommitId {
        if self.view.is_candidate() {
            CommitId::from_bytes([u8::MAX; 32])
        } else {
            self.view.commit()
        }
    }

    /// The view to release the kept answer `cached` through: this
    /// disclosure's, relying on every witness the answer read. `None` once
    /// the reader may no longer read one, which an unchanged posture does
    /// not tell.
    pub(super) fn relying(
        &self,
        pinned: &Pinned,
        cached: &Cached,
    ) -> Result<Option<Arc<ReadView>>, Error> {
        self.over(pinned, &cached.witnesses, Source::Kept)
    }

    /// The same for an answer whose recipe just ran here. The rows it read
    /// tell on their own whether it may be handed over, so a posture that
    /// moved without hiding one of them refuses nothing.
    pub(super) fn observing(
        &self,
        pinned: &Pinned,
        cached: &Cached,
    ) -> Result<Option<Arc<ReadView>>, Error> {
        self.over(pinned, &cached.witnesses, Source::Ran)
    }

    /// Whether this reader may still read every one of `witnesses`.
    pub(super) fn reads(
        &self,
        pinned: &Pinned,
        witnesses: &BTreeSet<Witness>,
    ) -> Result<bool, Error> {
        Ok(self.over(pinned, witnesses, Source::Kept)?.is_some())
    }

    fn over(
        &self,
        pinned: &Pinned,
        needed: &BTreeSet<Witness>,
        source: Source,
    ) -> Result<Option<Arc<ReadView>>, Error> {
        let Some(read) = witnesses(needed) else {
            return Ok(None);
        };
        if read.is_empty() && source == Source::Kept {
            return Ok(Some(self.view.clone()));
        }
        // An attempt is one answer: its preview releases the shared view.
        let view = match pinned.is_attempt() {
            true => self.view.clone(),
            false => self.view.for_answer(),
        };
        if !view.rely_on_witnesses(read)? {
            return Ok(None);
        }
        let released = pinned.is_attempt() || hands_over(pinned, &view, source)?;
        Ok(released.then_some(view))
    }

    /// Whether answers kept under this disclosure may still be handed to the
    /// request that began with it. The head may have moved since: what it
    /// hides now is refused with the witness that led to it, and what else
    /// it shows is for the next request to see.
    pub(super) fn holds(&self, pinned: &Pinned) -> Result<bool, Error> {
        if pinned.is_attempt() {
            return self.current(pinned);
        }
        Ok(pinned.posture()? == self.posture && hands_over(pinned, &self.view, Source::Kept)?)
    }

    /// Whether an answer under this disclosure may be handed to anyone now.
    /// The preview releases an attempt's answers itself, once, at its end.
    pub(super) fn current(&self, pinned: &Pinned) -> Result<bool, Error> {
        if pinned.is_attempt() {
            return Ok(self.same_view(&Self::capture(pinned)?));
        }
        Ok(
            hands_over(pinned, &self.view, Source::Kept)?
                && self.same_view(&Self::capture(pinned)?),
        )
    }
}

/// Where an answer about to be handed over comes from.
#[derive(Clone, Copy, Eq, PartialEq)]
enum Source {
    /// Its reads are not kept row by row, so it needs the exact posture.
    Kept,
    Ran,
}

/// Whether what a memo answers through `view` may be handed over now.
fn hands_over(pinned: &Pinned, view: &ReadView, source: Source) -> Result<bool, Error> {
    let (observed, cached): (&[_], &[_]) = match source {
        Source::Ran => (&[view], &[]),
        Source::Kept => (&[], &[view]),
    };
    let fence = ReleaseFence::Memo { observed, cached };
    match pinned.core.release_after(fence, None, || Ok(())) {
        Ok(()) => Ok(true),
        Err(ref e)
            if matches!(
                worth_query_runtime::error_inner(e),
                worth_query_runtime::ErrorInner::ReleaseUnavailable
            ) =>
        {
            Ok(false)
        }
        Err(failed) => Err(failed),
    }
}

/// Reconstruct exactly the same authorization obligations for reuse and inspection.
pub(super) fn witnesses(read: &BTreeSet<Witness>) -> Option<Vec<(EntityId, ScopeKey, Rights)>> {
    read.iter()
        .map(|w| {
            let (builtin, domain) = &w.needed;
            let needed = Rights::from_stored(*builtin, domain.iter().copied())?;
            Some((w.entity, w.scope, needed))
        })
        .collect()
}
