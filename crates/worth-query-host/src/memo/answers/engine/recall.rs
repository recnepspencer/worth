//! Finds a kept answer whose own reads stand here. What it was given is
//! still to be settled, unless nothing below it moved since.
use std::collections::BTreeSet;
use std::sync::Arc;

use worth_id::CommitId;
use worth_relational::{ReadsToCompare, RecordedRead, RecordedReads, Standing};

use super::publish::Finding;
use super::validate::Verify;
use super::{lock, Descent, Ended, Engine, Frame, Left, Mode, Request, Settled};
use crate::read::answers::dependencies::{self, Compared};
use crate::read::answers::record;
use crate::Error;
use worth_query_runtime::{Cached, FlightKey, Landed, Lookup, MemoStore};

pub(super) enum Begun {
    Done(Settled),
    Check(Verify),
    Run,
}

/// A kept answer whose own reads stand on this pin.
struct Candidate {
    cached: Arc<Cached>,
    /// The commit it was last known to answer at.
    from: CommitId,
    /// Which of its reads the branch may have crossed since.
    selection: ReadsToCompare,
    /// Whether what it was given stands as well.
    current: bool,
    /// Whether it is kept where another request on this pin finds it.
    resident: bool,
    /// The state of the saved answers when its row was read.
    stored: Option<u64>,
}

/// Whether what one place keeps can answer here.
enum Found {
    Nothing,
    /// It stands, but this reader may not read what it rests on now.
    Unreadable,
    Stands(Candidate),
}

fn uncrossed() -> ReadsToCompare {
    ReadsToCompare::Crossed(BTreeSet::new())
}

impl<'a> Engine<'a> {
    /// What this request already settled for `frame`, and whether a debt on
    /// it must be paid by running the recipe again.
    fn earlier(
        &self,
        at: &Descent<'_>,
        frame: &mut Frame<'_>,
    ) -> Result<(Option<Settled>, bool), Ended> {
        let id = frame.request.identity();
        if frame.request.decl.requires_fresh_occurrence() {
            return Ok((None, false));
        }
        if frame.due.is_none() {
            frame.due = at.dues.collect(id);
        }
        let earlier = lock(&self.book).done.get(&id).cloned();
        // The later run's meter is discarded when the serial prefix
        // changes. Pay its leaf here, including loans and peak demand.
        // A miss spends nothing. Nested debts need the normal descent.
        if frame.due.is_some()
            && let Some(settled) = &earlier
        {
            if let (Some(cost), Some(number)) = (&settled.cost, settled.publication)
                && at.work.replay_cost(cost)?
            {
                at.dues.published((id, number), frame.due.take());
            } else {
                return Ok((None, settled.ran));
            }
        }
        Ok((earlier, false))
    }

    /// Finds how `frame` is answered, leading its flight unless it already
    /// is answered.
    pub(super) fn begin(
        &self,
        at: &Descent<'_>,
        frame: &mut Frame<'a>,
        left: &mut Left,
    ) -> Result<Begun, Ended> {
        let recalls = self.recalls(frame.request.decl);
        let (found, owed) = loop {
            let (earlier, owed) = self.earlier(at, frame)?;
            if let Some(settled) = earlier {
                // One that landed since this frame took the lead leaves
                // nothing for the lead to do.
                frame.lead = None;
                let view = match settled.ran {
                    true => self.observing(&settled.cached)?,
                    false => self.relying(&settled.cached)?,
                };
                let view = view.ok_or(Error::release_unavailable())?;
                left.rely(&settled.cached, view, settled.ran)?;
                at.dues.found(frame.request.identity(), settled.publication);
                return Ok(Begun::Done(settled));
            }
            if frame.lead.is_some() || self.mode == Mode::Recall {
                break (None, owed);
            }
            let private = (!(recalls && self.shares())).then_some(self.number);
            let key = FlightKey::Produce(frame.request.key, private);
            match MemoStore::acquire(self.memo(), key, at.work.cancellation())? {
                Lookup::Lead(lead) => frame.lead = Some(lead),
                Lookup::Landed(Landed::Value(landed))
                    if recalls
                        && worth_query_runtime::accept_flight(
                            lock(&self.book)
                                .done
                                .contains_key(&frame.request.identity()),
                            owed,
                            landed.from == self.disclosure.commit(),
                        ) =>
                {
                    break (Some(landed), owed);
                }
                Lookup::Landed(_) | Lookup::Retry => {
                    at.work.require_running()?;
                    // What it waited for may have been refused because the
                    // reader's posture moved. No recipe can answer under
                    // the old one.
                    if self.moved()? {
                        return Err(Error::release_unavailable().into());
                    }
                }
            }
        };
        if !recalls || owed {
            return Ok(Begun::Run);
        }
        let found = match found {
            Some(cached) => self.landed(cached)?,
            None => self.candidate(&frame.request)?,
        };
        match found {
            Found::Nothing => Ok(Begun::Run),
            Found::Unreadable => {
                frame.local = true;
                Ok(Begun::Run)
            }
            Found::Stands(candidate) => self.consider(at, frame, candidate, left),
        }
    }

    /// The committed reading may still have the old child digest when a
    /// released preview already computed its replacement. Validate that
    /// candidate in turn, reusing the answers just settled on this pin.
    pub(super) fn replacement(
        &self,
        at: &Descent<'_>,
        frame: &mut Frame<'_>,
        left: &mut Left,
    ) -> Result<Begun, Ended> {
        if frame.check.take().is_some_and(|check| check.may_adopt)
            && let Some(candidate) = self.previewed(&frame.request)?
        {
            return self.consider(at, frame, candidate, left);
        }
        Ok(Begun::Run)
    }

    fn landed(&self, cached: Arc<Cached>) -> Result<Found, Error> {
        if !record::installed(self.pinned, &cached.reads) {
            return Ok(Found::Nothing);
        }
        Ok(Found::Stands(Candidate {
            from: cached.from,
            cached,
            selection: uncrossed(),
            current: true,
            resident: false,
            stored: None,
        }))
    }

    /// Answers with `candidate` if nothing below it is left to settle.
    fn consider(
        &self,
        at: &Descent<'_>,
        frame: &mut Frame<'_>,
        candidate: Candidate,
        left: &mut Left,
    ) -> Result<Begun, Ended> {
        let Candidate {
            cached,
            from,
            selection,
            current,
            resident,
            stored,
        } = candidate;
        let request = &frame.request;
        let owed = self.persists() && !request.slot.backed(self.pinned, &cached)?;
        if cached.asks() && (!current || owed) {
            // Only the branch graph certifies untouched child edges. A save
            // needs every backing row. Rebuild a nonempty inherited disclosure
            // from its children so replaced obligations are retired exactly.
            let inherited = cached.direct.as_ref().is_some_and(|direct| {
                direct.witnesses != *cached.witnesses
                    || direct.deadlines != *cached.deadline_sources
            });
            let selection = if owed || inherited {
                ReadsToCompare::All
            } else {
                selection
            };
            if matches!(selection, ReadsToCompare::All) {
                // The last it asked is needed last.
                let given = cached.reads.reads().iter().rev().filter_map(|read| {
                    let RecordedRead::Asked {
                        recipe, question, ..
                    } = read
                    else {
                        return None;
                    };
                    Some(self.disclosure.key(recipe.question_key(question)))
                });
                let mut memo = self.memo().lock().map_err(Error::from)?;
                memo.hold_on(given, self.disclosure.commit())?;
            }
            let mut check = Verify::new(cached, from, selection, stored);
            check.may_adopt = resident || stored.is_some();
            return Ok(Begun::Check(check));
        }
        let Some(view) = self.relying(&cached)? else {
            // A leaf is kept for everyone who can read what it rests on. An
            // answer given others may only have been given different ones.
            frame.local = !cached.asks();
            return Ok(Begun::Run);
        };
        let finding = Finding {
            cached,
            view: Some(view),
            from: Some(from),
            covered: true,
            record: !resident,
            save: owed,
            ran: false,
        };
        self.finish(at, frame, finding, left).map(Begun::Done)
    }

    fn candidate(&self, request: &Request) -> Result<Found, Error> {
        if self.pinned.is_attempt() {
            return self.unpublished(request);
        }
        match self.resident(request)? {
            Found::Nothing => {}
            found @ (Found::Unreadable | Found::Stands(_)) => return Ok(found),
        }
        if let Some(saved) = self.saved(request)? {
            return Ok(Found::Stands(saved));
        }
        if let Some(forked) = self.forked(request)? {
            return Ok(Found::Stands(forked));
        }
        Ok(self
            .previewed(request)?
            .map_or(Found::Nothing, Found::Stands))
    }

    /// Whether the witnesses `cached` itself relied on can be read here.
    /// Those of an answer it was given are met as that answer settles.
    fn reads_own(&self, cached: &Cached) -> Result<bool, Error> {
        let Some(direct) = &cached.direct else {
            return Ok(self.relying(cached)?.is_some());
        };
        self.disclosure.reads(self.pinned, &direct.witnesses)
    }

    fn resident(&self, request: &Request) -> Result<Found, Error> {
        let (pinned, at) = (self.pinned, self.disclosure.commit());
        let graph = pinned.core.rel.readings();
        let mut tried = Vec::new();
        loop {
            let found = self.memo().lock()?.lookup(request.key, at, &tried)?;
            let Some((cached, standing)) = found else {
                return Ok(Found::Nothing);
            };
            let id = match standing {
                Standing::Current(id) | Standing::Compare { id, .. } => id,
                Standing::Unknown => return Ok(Found::Nothing),
            };
            if !record::installed(pinned, &cached.reads) {
                tried.push(id);
                continue;
            }
            let Standing::Compare {
                basis,
                reads,
                token,
                ..
            } = standing
            else {
                return Ok(Found::Stands(Candidate {
                    from: cached.from,
                    cached,
                    selection: uncrossed(),
                    current: true,
                    resident: true,
                    stored: None,
                }));
            };
            let Some(old) = dependencies::previous(pinned, &self.disclosure, basis)? else {
                tried.push(id);
                continue;
            };
            let compared = match cached.reads.can_compare(&old.view, &self.disclosure.view) {
                true => self.compare(&cached.reads, &old.view, &reads)?,
                false => Compared::Moved,
            };
            if compared == Compared::Moved {
                graph.lock()?.refute(id, at, token);
                tried.push(id);
                continue;
            }
            // A hidden witness can make a deleted row look unchanged. Only
            // an authorized answer at the head can extend the span.
            if !self.reads_own(&cached)? {
                return Ok(Found::Unreadable);
            }
            if compared == Compared::Same
                && !self.disclosure.fenced_by_another()
                && !graph.lock()?.confirm(id, at, token)
            {
                // The branch moved meanwhile, and may have crossed more.
                continue;
            }
            return Ok(Found::Stands(Candidate {
                from: cached.from,
                cached,
                selection: reads,
                current: compared == Compared::Same,
                resident: true,
                stored: None,
            }));
        }
    }
}

mod sources;
