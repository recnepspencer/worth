//! Readings of an unpublished head, and what later readings adopt of them.
//! The pin that asks compares every read behind an answer, under its own
//! disclosure, with the rows the preview showed. No digest or commit id is
//! trusted, so whatever moved in between is a miss.
use std::sync::Arc;

use worth_query_decl::{decode_atomic, Declares, Producer, ProducerDecl, WorthProducer};
use worth_relational::{ReadingKey, ReadsToCompare};

use super::persisted::{recall, Slot};
use super::{dependencies, publication::Pending, Call, Confined, MemoDisclosure, Reading};
use crate::disclose::Pinned;
use crate::memo::{include, Answer, Answers, Cached};
use crate::read::PinnedSnapshot;
use crate::Error;

/// A released preview's answer to `key` whose reads stand here unchanged.
/// The caller still checks its witnesses.
fn candidate(pinned: &Pinned, disclosure: &MemoDisclosure, key: ReadingKey) -> Option<Arc<Answer>> {
    if !disclosure.view.epoch_certified() {
        return None;
    }
    let kept = pinned.core.memo.lock().ok()?.previewed(&key);
    let stands = |(basis, answer): (Arc<_>, Arc<Answer>)| {
        let reads = &answer.cached.reads;
        dependencies::compare(pinned, disclosure, reads, &basis, &ReadsToCompare::All)
            .unwrap_or(false)
            .then_some(answer)
    };
    kept.into_iter().find_map(stands)
}

/// The answer a published pin adopts, with what it demanded.
pub(super) fn adopt(
    pinned: &Pinned,
    disclosure: &MemoDisclosure,
    key: ReadingKey,
) -> Option<(Cached, Answers)> {
    let answer = candidate(pinned, disclosure, key)?;
    let cached = answer.cached.at(disclosure.commit());
    Some((cached, answer.children.clone()))
}

/// Stages everything below an adopted answer as if it had been computed
/// here: its parent took in all their reads, and those stand.
pub(super) fn carry(
    pinned: &Pinned,
    disclosure: &MemoDisclosure,
    children: Answers,
    persist: bool,
    pending: &mut Pending,
) -> Result<(), Error> {
    let mut below = Answers::new();
    for (key, child) in &children {
        include(&mut below, *key, child);
    }
    for (key, child) in below {
        let cached = Arc::new(child.cached.at(disclosure.commit()));
        if pending.reserve(pinned, key, &cached, &mut Default::default())? {
            if persist {
                let slot = Slot::bound(child.binding, child.output, disclosure.clone());
                (pending.saves).stage(slot, child.decl, disclosure, cached.clone());
            }
            pending.resident.insert(key, cached);
        }
    }
    Ok(())
}

impl Call {
    /// Leaves `answer` to the parent, and to the preview unless a typed
    /// ancestor may still refuse.
    fn preview(&mut self, pinned: &Pinned, key: ReadingKey, answer: Arc<Answer>) {
        if !self.inherited.deferred {
            pinned.keep(key, &answer);
        }
        self.evidence.get_mut().pending.previewed = Answers::from([(key, answer)]);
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
        let key = ReadingKey::new(identity, disclosure.posture.bytes(), &disclosure.view);
        let reusable = !decl.requires_fresh_occurrence();
        if reusable {
            let committed = match dependencies::preview(pinned, &disclosure, identity)? {
                Some(answer) => Some(answer),
                None => recall(pinned, decl, &reading, &disclosure)?.map(Arc::new),
            };
            let missed = committed.is_none().then_some(key);
            let earlier = missed.and_then(|key| candidate(pinned, &disclosure, key));
            if let Some(cached) = committed.or_else(|| Some(earlier.as_ref()?.cached.clone()))
                && let Some(view) = disclosure.relying(pinned, &cached)?
            {
                pinned.note_recall();
                call.evidence.get_mut().hit(&cached, view);
                if let Some(answer) = earlier {
                    call.preview(pinned, key, answer);
                }
                return Ok(decode_atomic(&cached.value).map_err(Error::from)?);
            }
        }
        let (value, output) = self.compute::<W, _>(&disclosure, reading, produce, call)?;
        let evidence = call.evidence.get_mut();
        if reusable
            && pinned.records()
            && !evidence.incomplete
            && let Some(cached) = evidence.complete(pinned, value, (disclosure.commit(), None))?
        {
            let memo = &pinned.core.memo;
            let charge =
                (memo.lock().map_err(Error::from)?).reserve(&cached, &mut evidence.recording);
            if let Some(charge) = charge {
                let slot = Slot::open(pinned, decl, &reading, disclosure)?;
                let answer = Answer {
                    cached,
                    decl,
                    binding: slot.binding,
                    output: slot.output,
                    children: std::mem::take(&mut evidence.pending.previewed),
                    _charge: charge,
                };
                call.preview(pinned, key, Arc::new(answer));
            }
        }
        Ok(output)
    }
}
