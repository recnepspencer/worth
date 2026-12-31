use super::{
    lock, passing, settle_disclosed, settled, Arc, Children, Demanded, Ended, Engine, Error,
    Identity, Mode, Pinned, Question, RecordedRead, RecordedReads, Settled, Work,
};

impl Engine<'_> {
    /// What every answer settled so far read itself, but `root`'s. For a
    /// request that ran each of them, this is all that its own answers rest
    /// on.
    pub(super) fn rests_on(&self, root: Option<Identity>) -> Vec<Arc<RecordedReads>> {
        let book = lock(&self.book);
        (book.done.iter())
            .filter(|(id, _)| Some(**id) != root)
            .map(|(_, settled)| settled.cached.reads.clone())
            .collect()
    }
}

/// Runs `question` and all it asks, for an answer written to the branch,
/// with what the answers it was given read.
pub(in crate::read::answers) fn observed(
    pinned: &Arc<Pinned>,
    work: &Work,
    question: &Question,
) -> Result<(Settled, Vec<Arc<RecordedReads>>), Ended> {
    let mode = Mode::Private { answering: true };
    settled(pinned, work, mode, |engine, at, left| {
        let request = engine.request(question)?;
        let root = request.identity();
        let (settled, _) = engine.settle(at, request, None, left)?;
        Ok(((settled, engine.rests_on(Some(root))), None))
    })
}

/// Settles again each answer `reads` was given, in the order it asked. `None`
/// from the first one that differs or has none here. A question that could
/// not be settled at all says nothing of the answer.
pub(in crate::read::answers) fn given(
    pinned: &Arc<Pinned>,
    work: &Work,
    reads: &RecordedReads,
    mode: Mode,
) -> Result<Option<Given>, Error> {
    // The caller has already entered through the reader's fence. An
    // answer walk can be nested inside a confined case and hand us a
    // private historical view. It belongs to that walk, never to a
    // captured snapshot. Each recipe still gets its own confinement.
    let settled = settle_disclosed(pinned, work, mode, |engine, at, left| {
        let mut answers = Children::default();
        for read in reads.reads() {
            let RecordedRead::Asked {
                recipe,
                question,
                answer_digest,
            } = read
            else {
                continue;
            };
            let request = match engine.request(&(*recipe, question.clone())) {
                Ok(request) => request,
                Err(ref e)
                    if matches!(
                        worth_query_runtime::error_inner(e),
                        worth_query_runtime::ErrorInner::Undeclared { .. }
                    ) =>
                {
                    return Ok((None, None))
                }
                Err(error) => return Err(error.into()),
            };
            let (settled, lead) = match engine.settle(at, request, None, left) {
                Ok(settled) => settled,
                Err(Demanded::Host(error)) if !passing(&error) && !engine.moved()? => {
                    return Ok((None, None));
                }
                Err(ended) => return Err(ended),
            };
            engine.deliver(lead, &settled);
            if !settled.covered {
                // Nothing would tell when it stops holding.
                return Err(Error::observation_unavailable().into());
            }
            if settled.digest != *answer_digest {
                return Ok((None, None));
            }
            answers.settled(&settled);
        }
        let reads = engine.rests_on(None);
        Ok((Some(Given { answers, reads }), None))
    })?;
    Ok(settled)
}

/// Answers found to be the recorded ones.
pub(in crate::read::answers) struct Given {
    pub(in crate::read::answers) answers: Children,
    /// See [`Engine::rests_on`].
    pub(in crate::read::answers) reads: Vec<Arc<RecordedReads>>,
}
