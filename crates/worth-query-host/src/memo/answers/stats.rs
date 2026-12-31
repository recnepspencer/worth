//! Counts what recipes ran and what was recalled, for the selections an
//! operator asked about.
use std::sync::Arc;

use worth_id::CommitId;
use worth_query_decl::lowering::ProducerDecl;
use worth_query_decl::lowering::{Declares, Producer, WorthRecipe};

use super::{asking, MemoDisclosure, Pinned, PinnedSnapshot};
use crate::memo::{Completion, ProducerStats, Selection};
use crate::{Diagnostics, Error};

fn selection(
    decl: ProducerDecl,
    disclosure: &MemoDisclosure,
    question: Option<[u8; 32]>,
) -> Selection {
    (
        decl.name(),
        disclosure.posture.bytes(),
        disclosure.view.relation_epoch(),
        question,
    )
}

impl Diagnostics {
    /// Sample one question or, with None, all questions of W for this
    /// disclosure posture and relation epoch. Starts counting on first use.
    #[inline]
    pub fn question_stats<W: WorthRecipe>(
        &self,
        snapshot: &PinnedSnapshot<impl Declares<Producer, W>>,
        question: Option<&W::Question>,
    ) -> Result<ProducerStats, Error> {
        self.home
            .upgrade()
            .ok_or(worth_relational::Error::HomeClosed)?
            .reading_stats::<W>(&snapshot.inner, question)
    }
}

impl crate::home::Core {
    fn reading_stats<W: WorthRecipe>(
        self: &std::sync::Arc<Self>,
        snapshot: &crate::read::PinnedCore,
        question: Option<&W::Question>,
    ) -> Result<ProducerStats, Error> {
        self.lowered.confinement().check()?;
        let decl = W::PRODUCER;
        let pinned = snapshot.pinned()?;
        if !Arc::ptr_eq(self, &pinned.core) {
            return Err(Error::unsupported(decl.name(), "foreign snapshot"));
        }
        let disclosure = MemoDisclosure::capture(pinned)?;
        let identity = question
            .map(|question| {
                let (recipe, bytes) = asking::encoded::<W>(question)?;
                Ok::<_, Error>(recipe.question_key(&bytes))
            })
            .transpose()?;
        let key = selection(decl, &disclosure, identity);
        Ok(self.memo.lock()?.samples.sample(key))
    }
}

/// Counts a recipe about to run for a published commit.
pub(super) fn ran(
    pinned: &Pinned,
    decl: ProducerDecl,
    disclosure: &MemoDisclosure,
    question: [u8; 32],
) -> Result<(), Error> {
    count(pinned, decl, disclosure, question, |stats| {
        stats.settlement.executions += 1;
        stats.memo_misses += u64::from(!decl.requires_fresh_occurrence());
    })
}

/// Counts an answer computed at `from` and released again.
pub(super) fn recalled(
    pinned: &Pinned,
    decl: ProducerDecl,
    disclosure: &MemoDisclosure,
    question: [u8; 32],
    from: CommitId,
) -> Result<(), Error> {
    if !pinned.is_attempt() {
        pinned.core.memo.lock()?.validated_hit();
    }
    let skipped = from != pinned.commit();
    count(pinned, decl, disclosure, question, |stats| {
        stats.settlement.attempts.of(pinned.scope()).replays += 1;
        if pinned.is_attempt() {
            return;
        }
        stats.memo_hits += 1;
        stats.settlement.footprint_skips += u64::from(skipped);
    })
}

/// Count the callback independently of whether its request can publish.
pub(super) fn attempted(
    pinned: &Pinned,
    decl: ProducerDecl,
    disclosure: &MemoDisclosure,
    question: [u8; 32],
    declined: Option<bool>,
    pending: &mut Vec<Completion>,
) -> Result<(), Error> {
    count(pinned, decl, disclosure, question, |stats| {
        let attempt = stats.settlement.attempts.of(pinned.scope());
        if let Some(declined) = declined {
            if let Some(origin) = stats.origin {
                pending.push(Completion::new(&pinned.core.memo, pinned.scope(), origin));
            }
            attempt.executions += 1;
            attempt.declined += u64::from(declined);
            stats.settlement.preview_executions += u64::from(pinned.is_attempt());
        } else {
            attempt.stopped += 1;
        }
    })
}

fn count(
    pinned: &Pinned,
    decl: ProducerDecl,
    disclosure: &MemoDisclosure,
    question: [u8; 32],
    mut event: impl FnMut(&mut ProducerStats),
) -> Result<(), Error> {
    let mut memo = pinned.core.memo.lock()?;
    if memo.samples.is_empty() {
        return Ok(());
    }
    for asked in [None, Some(question)] {
        let selected = selection(decl, disclosure, asked);
        if let Some(stats) = memo.samples.get_mut(&selected) {
            event(stats);
        }
    }
    Ok(())
}
