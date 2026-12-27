//! Readings of an unpublished head, and what later readings adopt of them.
//! The pin that asks compares every read behind an answer, under its own
//! disclosure, with the rows the preview showed. No digest or commit id is
//! trusted, so whatever moved in between is a miss.
use std::sync::Arc;

use worth_query_decl::{decode_atomic, Declares, Producer, ProducerDecl, WorthProducer};
use worth_relational::{ReadingKey, ReadsToCompare};

use super::persisted::Slot;
use super::{dependencies, Call, Confined, MemoDisclosure, Reading};
use crate::disclose::Pinned;
use crate::memo::{Answer, Answers, Cached};
use crate::read::PinnedSnapshot;
use crate::Error;

/// `reading`'s committed memo, if it is still valid on the rows of
/// `disclosure`. Reads the slot and writes nothing, so it needs no leave to
/// persist. A candidate that moves its relation epoch has no memo: landing
/// it would start an epoch nothing was computed at.
fn recall(
    pinned: &Pinned,
    named @ (decl, _): (ProducerDecl, [u8; 32]),
    reading: &Reading<'_>,
    disclosure: &MemoDisclosure,
) -> Result<Option<Cached>, Error> {
    if !disclosure.view.epoch_certified() {
        return Ok(None);
    }
    Slot::open(pinned, named, reading, disclosure.clone())?.lookup(pinned, decl)
}

/// A released preview's answer to `key` whose reads stand here unchanged,
/// with everything below it there. The caller still checks its witnesses.
fn candidate(pinned: &Pinned, disclosure: &MemoDisclosure, key: ReadingKey) -> Option<Answers> {
    if !disclosure.view.epoch_certified() {
        return None;
    }
    let previews = pinned.core.memo.lock().ok()?.previewed(&key);
    let stands = |(basis, kept): (Arc<_>, Arc<Answers>)| {
        let reads = &kept.get(&key)?.cached.reads;
        dependencies::compare(pinned, disclosure, reads, &basis, &ReadsToCompare::All)
            .unwrap_or(false)
            .then_some(kept)
    };
    let kept = previews.into_iter().find_map(stands)?;
    let (mut found, mut next) = (Answers::new(), vec![key]);
    while let Some(key) = next.pop() {
        if let Some(answer) = kept.get(&key)
            && found.insert(key, answer.clone()).is_none()
        {
            let below = answer.cached.demands.named().into_iter().flatten();
            next.extend(below.map(|demand| disclosure.key(demand.identity)));
        }
    }
    Some(found)
}

/// The answer a published pin adopts, and the ones below it: their reads
/// are among its own, and those stand.
pub(super) fn adopt(
    pinned: &Pinned,
    disclosure: &MemoDisclosure,
    key: ReadingKey,
) -> Option<(Cached, Answers)> {
    let mut found = candidate(pinned, disclosure, key)?;
    let cached = found.remove(&key)?.cached.at(disclosure.commit());
    Some((cached, found))
}

impl Call {
    /// Leaves `answers` to the preview, once no typed ancestor may refuse.
    fn preview(&mut self, pinned: &Pinned, answers: Answers) {
        let kept = &mut self.evidence.get_mut().pending.previewed;
        kept.extend(answers);
        if !self.inherited.deferred {
            pinned.keep(std::mem::take(kept));
        }
    }
}

impl<P> PinnedSnapshot<P> {
    /// Answers `reading` on an unpublished head: from a committed memo or an
    /// earlier preview that its changes leave valid, else by running it. It
    /// writes nothing, advances no branch graph and joins no flight.
    pub(super) fn produce_unpublished<W: WorthProducer, F: From<Error>>(
        &self,
        (decl, identity): (ProducerDecl, [u8; 32]),
        reading: Reading<'_>,
        produce: impl FnOnce(&Confined<'_, P>) -> Result<W::Output, F>,
        call: &mut Call,
    ) -> Result<W::Output, F>
    where
        P: Declares<Producer, W>,
    {
        let pinned = &self.pinned;
        let disclosure = MemoDisclosure::capture(pinned)?;
        let key = disclosure.key(identity);
        let reusable = !decl.requires_fresh_occurrence();
        if reusable {
            let committed = match dependencies::preview(pinned, &disclosure, identity)? {
                Some(answer) => Some(answer),
                None => recall(pinned, (decl, identity), &reading, &disclosure)?.map(Arc::new),
            };
            let missed = committed.is_none().then_some(key);
            let earlier = missed.and_then(|key| candidate(pinned, &disclosure, key));
            if let Some(cached) =
                committed.or_else(|| Some(earlier.as_ref()?.get(&key)?.cached.clone()))
                && let Some(view) = disclosure.relying(pinned, &cached)?
            {
                pinned.note_recall();
                call.evidence.get_mut().hit(&cached, view);
                if let Some(answers) = earlier {
                    call.preview(pinned, answers);
                }
                return Ok(decode_atomic(&cached.value).map_err(Error::from)?);
            }
        }
        let (value, output) = self.compute::<W, _>(&disclosure, reading, produce, call)?;
        let evidence = call.evidence.get_mut();
        if reusable && pinned.records() && !evidence.incomplete {
            let from = (disclosure.commit(), None);
            let slot = Slot::open(pinned, (decl, identity), &reading, disclosure)?;
            let Some(cached) = evidence.complete(pinned, value, slot.demand, from)? else {
                return Ok(output);
            };
            let memo = &pinned.core.memo;
            let charge =
                (memo.lock().map_err(Error::from)?).reserve(&cached, &mut evidence.recording);
            if let Some(_charge) = charge {
                let answer = Arc::new(Answer { cached, _charge });
                call.preview(pinned, Answers::from([(key, answer)]));
            }
        }
        Ok(output)
    }
}
