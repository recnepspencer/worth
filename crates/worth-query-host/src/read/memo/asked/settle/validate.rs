//! Validate the direct observations before walking an ordered prefix of asks.
use super::super::super::{dependencies, keys, record};
use super::{
    charge, child_cutoff, digest, Cached, Candidate, Children, Cut, Engine, Error, Origin,
    Progress, Request, Settled, Verify,
};
use std::{collections::BTreeSet, sync::Arc};
use worth_relational::{ReadingKey, ReadsToCompare, RecordedRead, Standing};

impl Engine<'_> {
    fn lookup(&self, req: &Request) -> Result<Option<Candidate>, Error> {
        let pin = &self.root.pinned;
        let at = self.disclosure.commit();
        if pin.is_attempt() && !self.disclosure.view.epoch_certified() {
            return Ok(None);
        }
        if let Some((cached, standing)) = pin.core.memo.lock()?.lookup(req.key, at, &[])? {
            let (basis, selection, current) = match standing {
                Standing::Current(_) if !pin.is_attempt() => {
                    (at, ReadsToCompare::Crossed(BTreeSet::new()), true)
                }
                Standing::Compare { basis, reads, .. } if !pin.is_attempt() => {
                    (basis, reads, false)
                }
                Standing::Current(_) | Standing::Compare { .. } | Standing::Unknown => {
                    (cached.from, ReadsToCompare::All, false)
                }
            };
            return Ok(Some(Candidate {
                cached,
                basis,
                selection,
                current,
            }));
        }
        if let Some(cached) = req.slot.row(pin, req.decl, None)? {
            return Ok(Some(Candidate {
                basis: cached.from,
                cached: Arc::new(cached),
                selection: ReadsToCompare::All,
                current: false,
            }));
        }
        let ancestors = pin
            .core
            .rel
            .readings()
            .lock()?
            .ancestors(&req.key, &self.disclosure.view);
        for source in ancestors {
            let Some(cached) = pin.core.memo.lock()?.candidate(source.id) else {
                continue;
            };
            let Some(old) =
                pin.core
                    .try_open_view(source.id.branch(), pin.reader, Some(source.at))?
            else {
                continue;
            };
            if old.posture.bytes() != source.posture || !self.authorized(&cached)? {
                continue;
            }
            if dependencies::compare(
                pin,
                &self.disclosure,
                &cached.reads,
                &old.view,
                &ReadsToCompare::All,
            )? {
                return Ok(Some(Candidate {
                    cached,
                    basis: at,
                    selection: ReadsToCompare::All,
                    current: false,
                }));
            }
        }
        Ok(None)
    }

    fn authorized(&self, cached: &Cached) -> Result<bool, Error> {
        let pin = &self.root.pinned;
        Ok(record::installed(pin, &cached.reads)
            && self.disclosure.relying(pin, cached)?.is_some()
            && self.disclosure.current(pin)?)
    }

    pub(super) fn candidate(&self, req: &Request) -> Result<Option<Candidate>, Error> {
        let Some(found) = self.lookup(req)? else {
            return Ok(None);
        };
        let pin = &self.root.pinned;
        if !self.authorized(&found.cached)? {
            return Ok(None);
        }
        if found.basis != self.disclosure.commit() || pin.is_attempt() {
            let Some(old) = keys::previous(pin, &self.disclosure, found.basis)? else {
                return Ok(None);
            };
            if !found
                .cached
                .reads
                .can_compare(&old.view, &self.disclosure.view)
                || !dependencies::compare(
                    pin,
                    &self.disclosure,
                    &found.cached.reads,
                    &old.view,
                    &found.selection,
                )?
            {
                return Ok(None);
            }
        }
        Ok(Some(found))
    }

    // A clean reverse edge needs only the child's current obligations.
    // Eviction or missing durable coverage sends it back through settlement.
    fn clean_child(&self, key: ReadingKey) -> Result<Option<Settled>, Error> {
        let pin = &self.root.pinned;
        let mut store = pin.core.memo.lock()?;
        let Some((cached, Standing::Current(_))) =
            store.lookup(key, self.disclosure.commit(), &[])?
        else {
            return Ok(None);
        };
        if self.persist
            && !store
                .backing
                .covers(cached.demand.binding, &cached, pin.commit())
        {
            return Ok(None);
        }
        Ok(Some(Settled {
            cached,
            covered: true,
        }))
    }

    /// Leave the cursor on a pending ask until the child returns. The first
    /// changed answer hands control back to the recipe without looking ahead.
    pub(super) fn validate(
        &mut self,
        req: &Request,
        check: &mut Verify,
        children: &mut Children,
        mut returned: Option<Settled>,
    ) -> Result<Option<Progress>, Error> {
        let pin = &self.root.pinned;
        loop {
            let pending = match check.old.reads.reads().get(check.cursor) {
                Some(RecordedRead::Asked {
                    recipe,
                    question,
                    answer_digest,
                }) => {
                    if returned.is_none()
                        && let ReadsToCompare::Crossed(crossed) = &check.selection
                        && !crossed.contains(&check.cursor)
                        && let Some(clean) =
                            self.clean_child(self.disclosure.key(recipe.question_key(question)))?
                    {
                        children.include(&clean);
                        check.cursor += 1;
                        continue;
                    }
                    Some((recipe, question, answer_digest))
                }
                Some(_) => {
                    check.cursor += 1;
                    continue;
                }
                None => None,
            };
            let stop = charge(self.work, 0, 0).err();
            let authorized = self.disclosure.current(pin)?;
            let equal = match (&returned, pending) {
                (Some(child), Some((_, _, expected))) if authorized && stop.is_none() => {
                    digest(&child.cached)? == *expected
                }
                _ => false,
            };
            match child_cutoff(
                authorized,
                stop.is_some(),
                pending.is_some(),
                returned.is_some(),
                equal,
                false,
            ) {
                Cut::Abort => return Err(stop.unwrap_or(Error::ReleaseUnavailable)),
                Cut::Settle => {
                    let (recipe, question, _) = pending.ok_or(Error::ReleaseUnavailable)?;
                    return Ok(Some(Progress::Child((*recipe, question.clone()))));
                }
                Cut::Next => {
                    let child = returned.take().ok_or(Error::ReleaseUnavailable)?;
                    children.include(&child);
                    check.cursor += 1;
                }
                Cut::Run => return Ok(None),
                Cut::Rebuild => {
                    let mut refreshed = check.old.at(self.disclosure.commit());
                    refreshed.demand = req.slot.demand;
                    if let Some(direct) = &refreshed.direct {
                        refreshed.witnesses = Arc::new(direct.witnesses.clone());
                        refreshed.deadline_rows = Arc::new(direct.deadlines.clone());
                    }
                    children.rebuild(&mut refreshed);
                    return self
                        .finish(
                            req,
                            Arc::new(refreshed),
                            Origin::Validated,
                            children.covered,
                        )
                        .map(Some);
                }
                Cut::Release => return Err(Error::ReleaseUnavailable),
            }
        }
    }
}
