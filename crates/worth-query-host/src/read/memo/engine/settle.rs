use super::*;

impl<'a> Engine<'a> {
    /// Settles `root` and whatever checking it needs settled first. Its lead
    /// stays with the caller, to land once the answer was published.
    pub(in super::super) fn settle(
        &self,
        at: &Descent<'_>,
        root: Request,
        mut body: Option<&mut Body<'_>>,
        left: &mut Left,
    ) -> Result<(Settled, Option<Leader<'a>>), Ended> {
        let mut stack = Vec::new();
        let mut frame = Frame::new(root);
        let mut returned = None;
        loop {
            let own = match &mut body {
                Some(body) if stack.is_empty() => Some(&mut **body),
                _ => None,
            };
            returned = match self.advance(at, &mut frame, returned, own, left) {
                Ok(Step::Child(question)) => {
                    // A cycle is met here as a flight that waits for itself.
                    let child = self.request(&question);
                    match child {
                        Ok(child) => {
                            stack.push(std::mem::replace(&mut frame, Frame::new(child)));
                            None
                        }
                        Err(error) => Some(Err(error.into())),
                    }
                }
                Ok(Step::Done(settled)) => {
                    let private = matches!(self.mode, Mode::Private { .. });
                    let fresh = frame.request.decl.requires_fresh_occurrence();
                    // One found on disk is found there again. Holding every
                    // one would hold more than the home may keep.
                    let elsewhere = settled.passing && settled.recalled();
                    if private || !(fresh || elsewhere) {
                        let done = &mut lock(&self.book).done;
                        done.insert(frame.request.identity(), settled.clone());
                    }
                    let Some(parent) = stack.pop() else {
                        return Ok((settled, frame.lead));
                    };
                    self.deliver(frame.lead.take(), &settled);
                    frame = parent;
                    Some(Ok(settled))
                }
                Err(ended) => {
                    let parent = stack.pop().filter(|_| !aborts(&ended));
                    let Some(parent) = parent else {
                        return Err(ended);
                    };
                    frame = parent;
                    Some(Err(ended))
                }
            };
        }
    }

    /// Hands a settled answer to the requests waiting for it. One that is
    /// not theirs to share leaves them to find their own.
    pub(super) fn deliver(&self, lead: Option<Leader<'_>>, settled: &Settled) {
        if let Some(lead) = lead
            && settled.covered
            && self.shares()
        {
            lead.deliver(settled.cached.clone());
        }
    }

    pub(super) fn advance(
        &self,
        at: &Descent<'_>,
        frame: &mut Frame<'a>,
        returned: Option<Result<Settled, Ended>>,
        body: Option<&mut Body<'_>>,
        left: &mut Left,
    ) -> Result<Step, Ended> {
        at.work.require_running()?;
        if frame.check.is_none() {
            match self.begin(at, frame, left)? {
                Begun::Done(settled) => return Ok(Step::Done(settled)),
                Begun::Check(check) => frame.check = Some(check),
                Begun::Run => return self.run(at, frame, body, left).map(Step::Done),
            }
        }
        if let Some(step) = self.validate(at, frame, returned, left)? {
            return Ok(step);
        }
        match self.replacement(at, frame, left)? {
            Begun::Done(settled) => return Ok(Step::Done(settled)),
            Begun::Check(check) => {
                frame.check = Some(check);
                if let Some(step) = self.validate(at, frame, None, left)? {
                    return Ok(step);
                }
            }
            Begun::Run => {}
        }
        self.run(at, frame, body, left).map(Step::Done)
    }
}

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
