use super::{
    dependencies, record, uncrossed, Arc, Cached, Candidate, Compared, Engine, Error, Found,
    ReadsToCompare, RecordedReads, Request,
};

impl<'a> Engine<'a> {
    pub(super) fn compare(
        &self,
        reads: &RecordedReads,
        old: &worth_relational::ReadView,
        selection: &ReadsToCompare,
    ) -> Result<Compared, Error> {
        dependencies::compare(self.pinned, &self.disclosure, reads, old, selection)
    }

    /// The answer saved in this question's slot, now kept for this commit.
    /// It stays the very answer the slot holds.
    pub(super) fn saved(&self, request: &Request) -> Result<Option<Candidate>, Error> {
        let revision = self.memo().lock()?.backing.revision;
        let Some((cached, compared)) = request.slot.lookup(self.pinned, request.decl)? else {
            return Ok(None);
        };
        let from = cached.from;
        Ok(Some(Candidate {
            cached: Arc::new(Cached {
                from: self.disclosure.commit(),
                ..cached
            }),
            from,
            selection: ReadsToCompare::All,
            current: compared == Compared::Same,
            resident: self.pinned.is_attempt(),
            stored: Some(revision),
        }))
    }

    /// An answer a branch this one forked from holds.
    pub(super) fn forked(&self, request: &Request) -> Result<Option<Candidate>, Error> {
        let core = &self.pinned.core;
        let ancestors =
            (core.rel.readings().lock()?).ancestors(&request.key, &self.disclosure.view);
        for source in ancestors {
            let Some(cached) = self.memo().lock()?.candidate(source.id) else {
                continue;
            };
            let old = core.try_open_view(source.id.branch(), self.pinned.reader, Some(source.at));
            // A parent that cannot be read any more only costs a run.
            let Ok(Some(old)) = old else {
                continue;
            };
            if old.posture.bytes() != source.posture
                || !record::installed(self.pinned, &cached.reads)
            {
                continue;
            }
            if let Some(found) = self.adopted(request, &cached, &old.view)? {
                return Ok(Some(found));
            }
        }
        Ok(None)
    }

    /// What a released preview kept, for the pin its rows reached.
    pub(super) fn previewed(&self, request: &Request) -> Result<Option<Candidate>, Error> {
        if !self.disclosure.view.epoch_certified() {
            return Ok(None);
        }
        let previews = self.memo().lock()?.previewed(&request.key);
        for (basis, kept) in previews {
            if let Some(answer) = kept.get(&request.key)
                && let Some(found) = self.adopted(request, &answer.cached, &basis)?
            {
                return Ok(Some(found));
            }
        }
        Ok(None)
    }

    /// `cached`, as this pin keeps it, if what it read on `old` reads the
    /// same here.
    pub(super) fn adopted(
        &self,
        request: &Request,
        cached: &Cached,
        old: &worth_relational::ReadView,
    ) -> Result<Option<Candidate>, Error> {
        let compared = self.compare(&cached.reads, old, &ReadsToCompare::All);
        // An earlier commit that cannot be compared only costs a run.
        let compared = compared.unwrap_or(Compared::Moved);
        if compared == Compared::Moved {
            return Ok(None);
        }
        let mut adopted = cached.at(self.disclosure.commit());
        adopted.demand = request.slot.demand;
        Ok(Some(Candidate {
            from: cached.from,
            cached: Arc::new(adopted),
            selection: ReadsToCompare::All,
            current: compared == Compared::Same,
            resident: false,
            stored: None,
        }))
    }

    /// Answers an unpublished head from what its changes leave valid. It
    /// advances no branch graph.
    pub(super) fn unpublished(&self, request: &Request) -> Result<Found, Error> {
        if !self.disclosure.view.epoch_certified() {
            return Ok(Found::Nothing);
        }
        if let Some(cached) = self.pinned.kept(&request.key) {
            return Ok(Found::Stands(Candidate {
                from: cached.from,
                cached,
                selection: uncrossed(),
                current: true,
                resident: true,
                stored: None,
            }));
        }
        let found = match self.committed(request)? {
            Some(found) => Some(found),
            None => match self.saved(request)? {
                Some(found) => Some(found),
                None => self.previewed(request)?,
            },
        };
        Ok(found.map_or(Found::Nothing, Found::Stands))
    }

    pub(super) fn committed(&self, request: &Request) -> Result<Option<Candidate>, Error> {
        let (pinned, readings) = (self.pinned, self.pinned.core.rel.readings());
        let mut tried = Vec::new();
        loop {
            let Some(private) = readings.lock()?.preview(&request.key, &tried) else {
                return Ok(None);
            };
            let (id, basis) = private.candidate();
            tried.push(id);
            let Some(cached) = self.memo().lock()?.peek(id) else {
                continue;
            };
            let Some(old) = dependencies::previous(pinned, &self.disclosure, basis)? else {
                continue;
            };
            let (reads, built) = private.advance(&old.view, &self.disclosure.view)?;
            if built {
                pinned.core.readings.lock()?.preview_diffs += 1;
            }
            if !record::installed(pinned, &cached.reads) {
                continue;
            }
            let compared = self.compare(&cached.reads, &old.view, &reads)?;
            if compared != Compared::Moved {
                return Ok(Some(Candidate {
                    from: cached.from,
                    cached,
                    // Only its own reads were compared with this head.
                    selection: ReadsToCompare::All,
                    current: compared == Compared::Same,
                    resident: true,
                    stored: None,
                }));
            }
        }
    }
}
