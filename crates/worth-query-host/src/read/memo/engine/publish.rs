//! Hands answers over once everything the request rests on was released.
//! Nothing is kept, saved or counted for a request that did not get there.
use std::ops::Bound::{Excluded, Unbounded};
use std::sync::atomic::Ordering;
use std::sync::Arc;

use worth_exec::Work;
use worth_home::ReleaseFence;
use worth_id::CommitId;
use worth_query_decl::ProducerDecl;
use worth_relational::{DirectDisclosure, ReadView, ReadingKey};

use super::{lock, Book, Descent, Ended, Engine, Frame, Identity, Mode, Request, Settled};
use crate::home::Pinned;
use crate::kernel::{child_cutoff, covers_answer, retain_answer, Retention};
use crate::memo::{Answer, Answers, Cached, Leader, Recording, Reservation};
use crate::read::memo::persisted::{Saves, Slot};
use crate::read::memo::stats;
use crate::Error;

/// What a question leaves its asker to release and to count, whether or not
/// it was answered.
#[derive(Default)]
pub(in crate::read::memo) struct Left {
    /// Views recipes read through, and what their answers rest on.
    pub(super) observed: Vec<Arc<ReadView>>,
    /// Views relying on what recalled answers rest on.
    relied: Vec<Arc<ReadView>>,
    hits: Vec<Hit>,
    pub(super) pending: Vec<crate::memo::Completion>,
}

struct Hit {
    decl: ProducerDecl,
    identity: Identity,
    from: CommitId,
}

impl Left {
    /// Takes on the obligations of `cached`, released through `view`. Its
    /// row identities survive changes to unprojected deadlines and to the
    /// display's sample.
    pub(super) fn rely(
        &mut self,
        cached: &Cached,
        view: Arc<ReadView>,
        ran: bool,
    ) -> Result<(), Error> {
        view.collect_deadlines(&cached.deadline_sources)?;
        match ran {
            true => self.observed.push(view),
            false => self.relied.push(view),
        }
        Ok(())
    }

    pub(super) fn repeated(&mut self, decl: ProducerDecl, cached: &Cached) {
        self.hits.push(Hit {
            decl,
            identity: cached.demand.identity,
            from: cached.from,
        });
    }

    /// Takes on a view the caller read through itself.
    pub(in crate::read::memo) fn observe(&mut self, view: Arc<ReadView>) {
        self.observed.push(view);
    }

    pub(super) fn append(&mut self, mut other: Self) {
        // The first child hands its whole subtree up the stack. Move its
        // buffers instead of copying every descendant at each level.
        if self.observed.is_empty()
            && self.relied.is_empty()
            && self.hits.is_empty()
            && self.pending.is_empty()
        {
            *self = other;
            return;
        }
        self.observed.append(&mut other.observed);
        self.relied.append(&mut other.relied);
        self.hits.append(&mut other.hits);
        self.pending.append(&mut other.pending);
    }

    /// A preview releases every observation itself, once, at its end.
    pub(super) fn release(&self, pinned: &Pinned) -> Result<(), Error> {
        if pinned.is_attempt() {
            return Ok(());
        }
        let observed: Vec<_> = self.observed.iter().map(Arc::as_ref).collect();
        let cached: Vec<_> = self.relied.iter().map(Arc::as_ref).collect();
        let fence = ReleaseFence::Memo {
            observed: &observed,
            cached: &cached,
        };
        pinned.core.release_after(fence, None, || Ok(()))
    }
}

/// What the answers one recipe was given add to its own.
pub(in crate::read::memo) struct Children {
    closure: DirectDisclosure,
    pub(super) covered: bool,
}

impl Default for Children {
    fn default() -> Self {
        Self {
            closure: DirectDisclosure::default(),
            covered: true,
        }
    }
}

impl Children {
    pub(super) fn include(&mut self, child: &Cached) {
        (self.closure.witnesses).extend(child.witnesses.iter().cloned());
        (self.closure.deadlines).extend(child.deadline_sources.iter().cloned());
    }

    pub(super) fn settled(&mut self, child: &Settled) {
        self.covered &= child.covered;
        self.include(&child.cached);
    }

    pub(super) fn add_to(mut self, cached: &mut Cached) {
        Arc::make_mut(&mut cached.witnesses).append(&mut self.closure.witnesses);
        Arc::make_mut(&mut cached.deadline_sources).append(&mut self.closure.deadlines);
    }

    /// `old` as it answers at `commit`, resting on these answers in place of
    /// the ones it was given before.
    pub(in crate::read::memo) fn under(self, old: &Cached, commit: CommitId) -> Cached {
        let mut cached = old.at(commit);
        if let Some(direct) = &cached.direct {
            cached.witnesses = Arc::new(direct.witnesses.clone());
            cached.deadline_sources = Arc::new(direct.deadlines.clone());
        }
        self.add_to(&mut cached);
        cached
    }
}

/// An answer about to settle its question.
pub(super) struct Finding {
    pub(super) cached: Arc<Cached>,
    pub(super) view: Option<Arc<ReadView>>,
    /// The commit a recalled answer was computed at.
    pub(super) from: Option<CommitId>,
    /// Whether another request may be answered with it.
    pub(super) covered: bool,
    pub(super) record: bool,
    pub(super) save: bool,
    pub(super) ran: bool,
}

/// An answer waiting for the request's release. Those it was given come
/// before it, so that it is recorded over theirs.
pub(super) struct Stage {
    identity: Identity,
    key: ReadingKey,
    cached: Arc<Cached>,
    /// The slot it is still to be saved in.
    save: Option<(Slot, ProducerDecl)>,
    record: bool,
    /// None for the request's own answer once it exceeds the budget: its
    /// asker holds it until it is saved in any case.
    charge: Option<Reservation>,
}

impl Book {
    /// Gives up the place the earliest staged answer would be kept in. One
    /// that is to be saved still is.
    fn keep_one_less(&mut self) -> bool {
        let kept = (self.staged.range_mut((Excluded(self.unkept), Unbounded)))
            .find(|(_, stage)| stage.record);
        let Some((&order, stage)) = kept else {
            return false;
        };
        self.unkept = order;
        stage.record = false;
        if let Some(charge) = &mut stage.charge {
            charge.give_up_entry();
        }
        if stage.save.is_none() {
            self.unstage(order);
        }
        true
    }

    /// Gives up the earliest staged answer.
    fn stage_one_less(&mut self) -> bool {
        let earliest = self.staged.first_key_value().map(|(&order, _)| order);
        earliest.inspect(|&order| self.unstage(order)).is_some()
    }

    fn unstage(&mut self, order: u64) {
        if let Some(stage) = self.staged.remove(&order)
            && self
                .done
                .get(&stage.identity)
                .is_some_and(Settled::recalled)
        {
            self.done.remove(&stage.identity);
        }
    }
}

impl Settled {
    /// Whether it can be found again where it was found, for nothing.
    pub(super) fn recalled(&self) -> bool {
        !self.ran && self.publication.is_none()
    }
}

impl Engine<'_> {
    pub(super) fn relying(&self, cached: &Cached) -> Result<Option<Arc<ReadView>>, Error> {
        self.disclosure.relying(self.pinned, cached)
    }

    pub(super) fn observing(&self, cached: &Cached) -> Result<Option<Arc<ReadView>>, Error> {
        self.disclosure.observing(self.pinned, cached)
    }

    /// Settles `frame` with `finding`, if it may be handed over now.
    pub(super) fn finish(
        &self,
        at: &Descent<'_>,
        frame: &mut Frame<'_>,
        finding: Finding,
        left: &mut Left,
    ) -> Result<Settled, Ended> {
        let (pinned, request) = (self.pinned, &frame.request);
        let cached = finding.cached;
        // A recipe that just ran is judged by the rows it read.
        let judged = finding.ran && !pinned.is_attempt();
        let authorized = finding.view.is_some() && (judged || !self.moved()?);
        let stop = at.work.require_running().err();
        let step = child_cutoff(authorized, stop.is_some(), false, true, true, true);
        let basis = covers_answer(
            finding.covered,
            frame.local,
            self.disclosure.fenced_by_another(),
            self.inspecting_history(),
        ) && self.disclosure.current(pinned)?;
        let covered = match retain_answer(step, basis) {
            Retention::Discard => {
                return Err(stop.map_or(Error::ReleaseUnavailable.into(), Ended::from));
            }
            Retention::Local => false,
            Retention::Covered => true,
        };
        left.rely(
            &cached,
            finding.view.ok_or(Error::ReleaseUnavailable)?,
            finding.ran,
        )?;
        if let Some(from) = finding.from {
            if pinned.is_attempt() {
                pinned.note_recall();
            }
            left.hits.push(Hit {
                decl: request.decl,
                identity: request.identity(),
                from,
            });
        }
        let shares = !matches!(self.mode, Mode::Private { .. });
        let stages = covered && shares && (finding.record || finding.save);
        let keeps = (finding.record, finding.save);
        let staged = stages && self.stage(request, &cached, keeps, &mut frame.recording)?;
        let charged = finding.ran || frame.dirty || frame.due.is_some();
        let publication = if charged && !request.decl.requires_fresh_occurrence() {
            let number = self.memo().lock().map_err(Error::from)?.touch();
            let publication = (request.identity(), number);
            at.dues.published(publication, frame.due.take());
            Some(number)
        } else {
            at.dues.found(request.identity(), None);
            None
        };
        Ok(Settled {
            digest: cached.digest(),
            cached,
            covered,
            publication,
            ran: finding.ran,
            cost: None,
            passing: stages && !staged,
        })
    }

    /// Stages `cached` to be kept, saved or both. An answer settles after
    /// those it was given, and one that stands spares them all, so the
    /// earliest give up their room to it.
    fn stage(
        &self,
        request: &Request,
        cached: &Arc<Cached>,
        (mut record, save): (bool, bool),
        recording: &mut Recording,
    ) -> Result<bool, Error> {
        let size = (cached.units(), cached.answer_bytes());
        let mut memo = self.memo().lock()?;
        let charge = loop {
            if let Some(charge) = memo.reserve(size, record, recording) {
                break Some(charge);
            }
            let mut book = lock(&self.book);
            let freed = match record && memo.is_full() {
                true => book.keep_one_less(),
                false => book.stage_one_less(),
            };
            if freed {
                continue;
            }
            if !record || !save {
                memo.not_admitted();
                if !save || !request.own {
                    return Ok(false);
                }
                break None;
            }
            record = false;
        };
        let order = memo.touch();
        let slot = save.then(|| (request.slot.clone(), request.decl));
        let stage = Stage {
            identity: request.identity(),
            key: request.key,
            cached: cached.clone(),
            save: slot,
            record,
            charge,
        };
        lock(&self.book).staged.insert(order, stage);
        Ok(true)
    }

    /// Releases all the request rests on, then saves and keeps what it
    /// settled, and only then lands the flight of its own question.
    pub(super) fn publish(
        self,
        work: &Work,
        left: Left,
        root: Option<(Leader<'_>, Arc<Cached>)>,
    ) -> Result<(), Error> {
        let pinned = self.pinned;
        work.require_running()?;
        if pinned.is_attempt() && self.moved()? {
            return Err(Error::ReleaseUnavailable);
        }
        left.release(pinned)?;
        let staged = std::mem::take(&mut lock(&self.book).staged);
        if pinned.is_attempt() {
            let kept = staged.into_values().filter_map(|stage| {
                let answer = Answer {
                    cached: stage.cached,
                    _charge: stage.charge?,
                };
                Some((stage.key, Arc::new(answer)))
            });
            for hit in &left.hits {
                stats::recalled(pinned, hit.decl, &self.disclosure, hit.identity, hit.from)?;
            }
            if !left.pending.is_empty() {
                pinned.pending.lock()?.extend(left.pending);
            }
            pinned.keep(kept.collect::<Answers>());
            return Ok(());
        }
        let mut saves = Saves::default();
        for stage in staged.values() {
            if let Some((slot, decl)) = &stage.save {
                saves.stage(slot.clone(), *decl, &self.disclosure, stage.cached.clone());
            }
        }
        if !saves.is_empty() {
            Slot::save(pinned, saves, work)?;
            left.release(pinned)?;
        }
        for hit in &left.hits {
            stats::recalled(pinned, hit.decl, &self.disclosure, hit.identity, hit.from)?;
        }
        let mut memo = self.memo().lock()?;
        for stage in staged.into_values().filter(|stage| stage.record) {
            // Its room passes from the request to the entry.
            drop(stage.charge);
            memo.record(stage.key, stage.cached);
        }
        drop(memo);
        for completed in left.pending {
            completed.release();
        }
        if let Some((lead, answer)) = root {
            lead.deliver(answer);
        }
        Ok(())
    }

    /// Leaves what was settled so far to be kept but not saved.
    pub(in crate::read::memo) fn save_nothing(&self) {
        for stage in lock(&self.book).staged.values_mut() {
            stage.save = None;
        }
    }

    pub(super) fn ran(&self) {
        self.ran.store(true, Ordering::Release);
    }
}
