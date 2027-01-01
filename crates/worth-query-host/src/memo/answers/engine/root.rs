use super::{
    ends_request, Arc, Cached, Cell, Demanded, Descent, Ended, Engine, Error, Leader, Left, Mode,
    Ordering, Pinned, Question, Settled, Work,
};

/// Whether nothing else in the request can be answered either.
pub(super) fn aborts(ended: &Ended) -> bool {
    matches!(ended, Demanded::Host(e) if matches!(worth_query_runtime::error_inner(e), worth_query_runtime::ErrorInner::ReleaseUnavailable))
        || ended.stop().is_some_and(ends_request)
}

/// Answers `question` by its installed recipe, for whoever holds `pinned`.
/// Hands over nothing that was not released.
pub(in crate::read::answers) fn answer(
    pinned: &Arc<Pinned>,
    work: &Work,
    question: &Question,
    mode: Mode,
) -> Result<Settled, Ended> {
    settled(pinned, work, mode, |engine, at, left| {
        engine.settle_root(at, engine.request(question)?, left)
    })
}

pub(in crate::read::answers) fn recall(
    pinned: &Arc<Pinned>,
    work: &Work,
    question: &Question,
) -> Result<Option<Settled>, Ended> {
    settled(pinned, work, Mode::Recall, |engine, at, left| {
        let mut request = engine.request(question)?;
        request.own = true;
        let found = engine.walk(at, request, None, left)?;
        if found.is_none() {
            engine.keep_nothing(left);
        }
        Ok((found.map(|(answer, _)| answer), None))
    })
}

impl<'a> Engine<'a> {
    pub(in crate::read::answers) fn settle_root(
        &self,
        at: &Descent<'_>,
        mut request: super::Request,
        left: &mut Left,
    ) -> Result<(Settled, Option<(Leader<'a>, Arc<Cached>)>), Ended> {
        request.own = true;
        let (settled, lead) = self.settle(at, request, None, left)?;
        let root = lead
            .filter(|_| settled.covered && self.shares())
            .map(|lead| (lead, settled.cached.clone()));
        Ok((settled, root))
    }
}

/// Releases and publishes what `run` settles under one request. A reader's
/// posture that moved before anything ran is met afresh, once.
pub(in crate::read::answers) fn settled<'a, T>(
    pinned: &'a Arc<Pinned>,
    work: &Work,
    mode: Mode,
    run: impl FnMut(
        &Engine<'a>,
        &Descent<'_>,
        &mut Left,
    ) -> Result<(T, Option<(Leader<'a>, Arc<Cached>)>), Ended>,
) -> Result<T, Ended> {
    pinned.check_read()?;
    settle_disclosed(pinned, work, mode, run)
}

pub(super) fn settle_disclosed<'a, T>(
    pinned: &'a Arc<Pinned>,
    work: &Work,
    mode: Mode,
    mut run: impl FnMut(
        &Engine<'a>,
        &Descent<'_>,
        &mut Left,
    ) -> Result<(T, Option<(Leader<'a>, Arc<Cached>)>), Ended>,
) -> Result<T, Ended> {
    if !pinned.is_attempt() && !matches!(mode, Mode::Private { .. }) {
        (pinned.core.rel)
            .track_readings(pinned.branch())
            .map_err(Error::from)?;
    }
    let ran = Cell::new(false);
    let mut attempt = || {
        let engine = Engine::new(pinned, mode)?;
        let mut left = Left::default();
        let settled = run(&engine, &Descent::top(work), &mut left);
        ran.set(engine.ran.load(Ordering::Acquire));
        match settled {
            Ok((answer, lead)) => {
                engine.publish(work, left, lead)?;
                Ok(Ok(answer))
            }
            // A refusal tells of the rows that led to it.
            Err(ended) => left.release(pinned).map(|()| Err(ended)),
        }
    };
    let is_withheld = |e: &Error| {
        matches!(
            worth_query_runtime::error_inner(e),
            worth_query_runtime::ErrorInner::ReleaseUnavailable
        )
    };
    match attempt() {
        Err(ref e) if !ran.get() && is_withheld(e) => attempt()?,
        Ok(Err(Demanded::Host(ref e))) if !ran.get() && is_withheld(e) => attempt()?,
        answer => answer?,
    }
}
