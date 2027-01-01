use super::{
    lock, passing, settle_disclosed, settled, Arc, Children, Demanded, Ended, Engine, Error,
    Identity, Mode, Pinned, Question, RecordedRead, RecordedReads, Settled, Work,
};

impl Engine<'_> {
    /// A watch needs the observations behind every edge, even on a root hit.
    /// Follow each distinct demand on this pin and reject a mismatched digest.
    pub(in crate::read::answers) fn dependencies(
        &self,
        at: &super::Descent<'_>,
        root: &Arc<RecordedReads>,
        left: &mut super::Left,
    ) -> Result<Vec<Arc<RecordedReads>>, Ended> {
        let mut out = Vec::new();
        let mut pending = vec![root.clone()];
        let mut witnesses = std::collections::BTreeSet::new();
        let mut seen = std::collections::BTreeSet::new();
        while let Some(reads) = pending.pop() {
            for read in reads.reads() {
                if let RecordedRead::Witness {
                    subject,
                    table,
                    selected: true,
                } = read
                    && witnesses.insert((*subject, *table))
                    && let Some(inputs) = super::super::answer::standing_reads(
                        self.pinned,
                        &self.disclosure.view,
                        *subject,
                        *table,
                        at.work,
                    )?
                {
                    pending.push(inputs);
                }
                if let RecordedRead::Asked {
                    recipe,
                    question,
                    answer_digest,
                } = read
                    && seen.insert(recipe.question_key(question))
                {
                    let request = self.request(&(*recipe, question.clone()))?;
                    let (answer, lead) = self.settle(at, request, None, left)?;
                    if answer.digest != *answer_digest {
                        return Err(Error::release_unavailable().into());
                    }
                    self.deliver(lead, &answer);
                    pending.push(answer.cached.reads.clone());
                }
            }
            out.push(reads);
        }
        Ok(out)
    }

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
