//! Settles what a kept answer was given, in the order it asked, until the
//! first one differs. No recipe runs for a question behind that one.
use std::sync::Arc;

use worth_id::CommitId;
use worth_relational::{ReadsToCompare, RecordedRead, Standing};

use super::publish::{Children, Finding};
use super::{Descent, Ended, Engine, Frame, Left, Settled, Step};
use crate::home::Question;
use crate::Error;
use worth_query_runtime::Cached;
use worth_query_runtime::{child_cutoff, Cut};

/// A kept answer whose own reads stand, and how far what it was given has
/// been settled.
pub(super) struct Verify {
    old: Arc<Cached>,
    from: CommitId,
    selection: ReadsToCompare,
    cursor: usize,
    children: Children,
    stored: Option<u64>,
    pub(super) may_adopt: bool,
}

impl Verify {
    pub(super) fn new(
        old: Arc<Cached>,
        from: CommitId,
        selection: ReadsToCompare,
        stored: Option<u64>,
    ) -> Self {
        Self {
            old,
            from,
            selection,
            cursor: 0,
            children: Children::default(),
            stored,
            may_adopt: false,
        }
    }

    /// The next question it asked, and the answer it was given.
    fn next(&mut self) -> Option<(Question, [u8; 32])> {
        while let Some(read) = self.old.reads.reads().get(self.cursor) {
            if let RecordedRead::Asked {
                recipe,
                question,
                answer_digest,
            } = read
            {
                return Some(((*recipe, question.clone()), *answer_digest));
            }
            self.cursor += 1;
        }
        None
    }

    /// Whether the branch may have moved the answer at the cursor.
    fn crossed(&self) -> bool {
        match &self.selection {
            ReadsToCompare::Crossed(crossed) => crossed.contains(&self.cursor),
            ReadsToCompare::All => true,
        }
    }
}

impl Engine<'_> {
    /// A resident answer nothing below which moved needs no settling. What
    /// it rests on is checked with the parent's own obligations.
    fn untouched(&self, question: &Question) -> Result<Option<Arc<Cached>>, Error> {
        let key = self.disclosure.key(question.0.question_key(&question.1));
        let commit = self.disclosure.commit();
        let mut memo = self.memo().lock()?;
        let Some((cached, Standing::Current(_))) = memo.lookup(key, commit, &[])? else {
            return Ok(None);
        };
        let saved = !self.persists()
            || (memo.backing).covers(cached.demand.binding, &cached, self.pinned.commit());
        Ok(saved.then_some(cached))
    }

    /// Advances the check of `frame` by the answer `returned` to it. `None`
    /// once its recipe must run instead.
    pub(super) fn validate(
        &self,
        at: &Descent<'_>,
        frame: &mut Frame<'_>,
        returned: Option<Result<Settled, Ended>>,
        left: &mut Left,
    ) -> Result<Option<Step>, Ended> {
        let Some(check) = &mut frame.check else {
            return Ok(None);
        };
        let mut returned = match returned {
            // The recipe meets the same refusal, and may answer around it.
            Some(Err(_)) => return Ok(None),
            Some(Ok(settled)) => Some(settled),
            None => None,
        };
        loop {
            let pending = check.next();
            if returned.is_none()
                && let Some((question, _)) = &pending
                && !check.crossed()
                && let Some(untouched) = self.untouched(question)?
            {
                check.children.include(&untouched);
                check.cursor += 1;
                continue;
            }
            let stop = at.work.require_running().err();
            let authorized = !self.moved()?;
            let equal = match (&returned, &pending) {
                (Some(child), Some((_, given))) => child.digest == *given,
                _ => false,
            };
            let step = child_cutoff(
                authorized,
                stop.is_some(),
                pending.is_some(),
                returned.is_some(),
                equal,
                false,
            );
            match (step, pending) {
                (Cut::Settle, Some((question, _))) => return Ok(Some(Step::Child(question))),
                (Cut::Next, _) => {
                    if let Some(child) = returned.take() {
                        frame.dirty |= child.publication.is_some();
                        check.children.settled(&child);
                    }
                    check.cursor += 1;
                }
                (Cut::Run, _) => return Ok(None),
                (Cut::Rebuild, _) => break,
                (Cut::Abort | Cut::Settle | Cut::Release, _) => {
                    return Err(stop.map_or(Error::release_unavailable().into(), Ended::from));
                }
            }
        }
        self.rebuild(at, frame, left)
    }

    /// The kept answer again, resting on what it was given now.
    fn rebuild(
        &self,
        at: &Descent<'_>,
        frame: &mut Frame<'_>,
        left: &mut Left,
    ) -> Result<Option<Step>, Ended> {
        let Some(check) = frame.check.take() else {
            return Ok(None);
        };
        let (old, slot) = (&check.old, &frame.request.slot);
        let covered = check.children.covered;
        let mut cached = check.children.under(old, self.disclosure.commit());
        cached.demand = slot.demand;
        let view = self.relying(&cached)?;
        if view.is_none() {
            return Ok(None);
        }
        let mut save = self.persists();
        if save
            && let Some(revision) = check.stored
            && cached.witnesses == old.witnesses
            && cached.deadline_sources == old.deadline_sources
        {
            // The row already says all of this.
            let mut memo = self.memo().lock().map_err(Error::from)?;
            if memo.backing.revision == revision {
                memo.backing.confirm(slot.demand.binding, &cached, None);
                save = false;
            }
        }
        let finding = Finding {
            cached: Arc::new(cached),
            view,
            from: Some(check.from),
            covered,
            // A preview's landing checks what is committed again itself.
            record: !self.pinned.is_attempt() || frame.dirty,
            save,
            ran: false,
        };
        self.finish(at, frame, finding, left)
            .map(|settled| Some(Step::Done(settled)))
    }
}
