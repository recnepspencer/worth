use super::keys::{footprint, recipe};
use super::{MemoDisclosure, Pinned, PinnedSnapshot, Reading};
use crate::memo::{ProducerStats, Selection};
use crate::{Error, Home};
use std::sync::Arc;
use worth_id::CommitId;
use worth_query_decl::{Declares, Producer, ProducerDecl, WorthProducer};

fn selection(
    pinned: &Pinned,
    decl: ProducerDecl,
    disclosure: &MemoDisclosure,
    reading: Option<&Reading<'_>>,
) -> Result<Selection, Error> {
    let digest = reading
        .map(|r| {
            footprint(pinned, decl, r, recipe(decl, r, disclosure.posture)).map(|key| key.finish())
        })
        .transpose()?;
    Ok((
        decl.name(),
        disclosure.posture.bytes(),
        disclosure.view.relation_epoch(),
        digest,
    ))
}

impl<P> Home<P> {
    /// Sample one memo reading or, with None, all readings of W for this
    /// disclosure posture and relation epoch. Starts counting on first use.
    #[inline]
    pub fn reading_stats<W: WorthProducer>(
        &self,
        snapshot: &PinnedSnapshot<P>,
        reading: Option<Reading<'_>>,
    ) -> Result<ProducerStats, Error>
    where
        P: Declares<Producer, W>,
    {
        self.core.reading_stats::<W>(&snapshot.inner, reading)
    }
}

impl crate::home::Core {
    fn reading_stats<W: WorthProducer>(
        self: &std::sync::Arc<Self>,
        snapshot: &crate::read::PinnedCore,
        reading: Option<Reading<'_>>,
    ) -> Result<ProducerStats, Error> {
        self.lowered.settlement.check()?;
        let decl = super::keys::fresh_producer(W::PRODUCER)?;
        let pinned = snapshot.pinned()?;
        if !Arc::ptr_eq(self, &pinned.core) {
            return Err(Error::unsupported(decl.name(), "foreign snapshot"));
        }
        let disclosure = MemoDisclosure::capture(pinned)?;
        let key = selection(pinned, decl, &disclosure, reading.as_ref())?;
        Ok(self.memo.lock()?.samples.sample(key))
    }
}

pub(super) fn record(
    pinned: &Pinned,
    decl: ProducerDecl,
    disclosure: &MemoDisclosure,
    reading: &Reading<'_>,
    from: Option<CommitId>,
) -> Result<(), Error> {
    let hit = from.is_some();
    let skipped = from.is_some_and(|commit| commit != pinned.commit());
    count(pinned, decl, disclosure, reading, |stats| {
        stats.executions += u64::from(!hit);
        stats.memo_misses += u64::from(!hit && !decl.requires_fresh_occurrence());
        stats.memo_hits += u64::from(hit);
        stats.footprint_skips += u64::from(skipped);
    })
}

fn count(
    pinned: &Pinned,
    decl: ProducerDecl,
    disclosure: &MemoDisclosure,
    reading: &Reading<'_>,
    event: impl Fn(&mut ProducerStats),
) -> Result<(), Error> {
    let mut memo = pinned.core.memo.lock()?;
    if memo.samples.is_empty() {
        return Ok(());
    }
    let key = selection(pinned, decl, disclosure, Some(reading))?;
    for digest in [None, key.3] {
        if let Some(stats) = memo.samples.get_mut(&(key.0, key.1, key.2, digest)) {
            event(stats);
        }
    }
    Ok(())
}

/// Counts a callback a preview completed. It takes up and leaves no counted
/// answer of the home.
pub(super) fn previewed(
    pinned: &Pinned,
    decl: ProducerDecl,
    disclosure: &MemoDisclosure,
    reading: &Reading<'_>,
) -> Result<(), Error> {
    count(pinned, decl, disclosure, reading, |stats| {
        stats.preview_executions += 1;
    })
}
