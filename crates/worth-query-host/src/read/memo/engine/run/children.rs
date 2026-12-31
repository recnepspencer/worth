use super::*;

impl Engine<'_> {
    /// Settles a question its caller computes from what the question names.
    pub(in crate::read::memo) fn node(
        &self,
        at: &Descent<'_>,
        node: &Question,
        body: &mut Body<'_>,
        left: &mut Left,
    ) -> Result<Settled, Ended> {
        let node = self.request(node)?;
        self.one(at, node, Some(body), left)
    }

    pub(super) fn one(
        &self,
        at: &Descent<'_>,
        request: Request,
        body: Option<&mut Body<'_>>,
        left: &mut Left,
    ) -> Result<Settled, Ended> {
        let (settled, lead) = self.settle(at, request, body, left)?;
        self.deliver(lead, &settled);
        Ok(settled)
    }

    /// Settles independent questions on the workers to spare, and leaves
    /// what a loop over them in asking order leaves.
    pub(super) fn each(
        &self,
        at: &Descent<'_>,
        questions: &[Question],
        left: &mut Left,
    ) -> Result<Vec<Settled>, Ended> {
        // Schedule each reusable question at its first position. Otherwise a
        // later copy can win the flight, forcing the earlier one to rerun
        // to settle its work debt. Keep every position for the recorded asks.
        let Some(first) = questions.first() else {
            return Ok(Vec::new());
        };
        let decl = self.pinned.core.installed.recipes.get(&first.0)?.decl;
        let mut positions = std::collections::BTreeMap::new();
        let mut unique = Vec::new();
        let mut order = Vec::with_capacity(questions.len());
        for question in questions {
            let index = if decl.requires_fresh_occurrence() {
                unique.len()
            } else {
                *positions
                    .entry(question.0.question_key(&question.1))
                    .or_insert(unique.len())
            };
            let repeat = index < unique.len();
            if !repeat {
                unique.push(question);
            }
            order.push((index, repeat));
        }
        let pieces: Vec<_> = (unique.into_iter().enumerate())
            .map(|(at, question)| Piece {
                at,
                question,
                run: BatchRun::default(),
                left: Mutex::default(),
            })
            .collect();
        let forked = MemoStore::fork(self.memo())?;
        // A worker's own stack may be smaller than the one asking.
        let caller = std::thread::current().id();
        let (dues, available, depth) = (&at.dues, at.room, at.depth);
        let settle = |work: &Work, piece: &Piece<'_>| {
            let room = crate::kernel::stack_room(
                std::thread::current().id() == caller,
                available,
                SHALLOW,
            );
            let _entered = forked.enter();
            let at = Descent {
                work,
                dues: dues.start(&piece.run),
                room,
                depth,
            };
            let mut left = Left::default();
            let answer = (self.request(piece.question).map_err(Ended::from))
                .and_then(|request| self.one(&at, request, None, &mut left));
            piece.run.spent(work);
            *lock(&piece.left) = left;
            answer.map_err(|ended| Refused {
                at: Some(piece.at),
                ended,
            })
        };
        let runs = pieces.iter().map(|piece| piece.run.clone()).collect();
        let mut settling = dues.settling(runs);
        let answers = (at.work)
            .map_ordered_checked(&pieces, settle, |piece: &Piece<'_>| settling(&piece.run));
        // A loop never reaches the questions after its refusal.
        let reached = match &answers {
            Err(Refused { at: Some(at), .. }) => at.saturating_add(1),
            _ => usize::MAX,
        };
        for piece in pieces.into_iter().take(reached) {
            left.append(std::mem::take(&mut *lock(&piece.left)));
        }
        let answers = answers.map_err(|refused| refused.ended)?;
        order
            .into_iter()
            .map(|(index, repeat)| {
                let answer = answers.get(index).ok_or(Error::ObservationUnavailable)?;
                if repeat {
                    left.repeated(decl, &answer.cached);
                }
                Ok(answer.clone())
            })
            .collect()
    }
}
