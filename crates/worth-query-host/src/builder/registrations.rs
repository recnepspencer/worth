use super::{
    Action, Approves, Arc, Declares, DetailOf, DetailRefusalOf, Draft, EndRef, Entity, Error,
    NoDetail, Occurrence, OpenOf, PairProducer, Producer, ProducerReads, ProducerStop, Settled,
    Unproduced, WorthAction, WorthApprovalCase, WorthPairProducer, WorthSettledRow, WorthSubject,
};

registrations! {
    // Typed declarations need no user-supplied closure. Visiting a part
    // again shares the registry keyed by its program-wide declaration.
    pub(super) fn register_derived(mut self) -> Self {
        self.bindings().settlement.register_reductions::<P>();
        P::register_folds(&mut self.bindings().installed.recipes);
        self
    }

    /// Settle one row per reached path. Returning None prunes the subtree.
    #[must_use]
    pub fn produce_paths<W>(
        mut self,
        decide: impl Fn(
                &mut ProducerReads<'_, W>,
                crate::PathStep<'_, W>,
            ) -> Result<Option<crate::Reached<W>>, Unproduced<W::Refusal>>
            + Send
            + Sync
            + 'static,
    ) -> Self
    where
        W: worth_query_decl::lowering::WorthPathProducer<
            Row: worth_query_decl::lowering::WorthSettledRow<Detail = worth_query_decl::lowering::NoDetail>,
        >,
        P: Declares<worth_query_decl::lowering::PathProducer, W>
            + Declares<worth_query_decl::lowering::Settled, W::Row>
            + Declares<Entity, W::Step>,
    {
        self.bindings().settlement.paths::<W>(decide);
        self
    }

    /// Settles one row per pair whose index entries meet; `None` stores no
    /// row. `decide` sees one pair and learns of no other: a total over
    /// pairs is a reading, never a settled row.
    #[must_use]
    pub fn produce_pairs<W>(
        mut self,
        decide: impl Fn(
                &mut ProducerReads<'_, W>,
                EndRef<W::Left>,
                EndRef<W::Right>,
            ) -> Result<Option<OpenOf<W::Row>>, Unproduced<W::Refusal>>
            + Send
            + Sync
            + 'static,
    ) -> Self
    where
        W: WorthPairProducer<Row: WorthSettledRow<Detail = NoDetail>>,
        P: Declares<PairProducer, W> + Declares<Settled, W::Row>,
    {
        self.bindings().settlement.pairs_without_detail::<W>(decide);
        self
    }

    /// The same, plus one restricted payload `detail` computes from inputs of
    /// the payload's own policy. Its refusal is stored inside the payload, so
    /// a reader without that right cannot tell it ran.
    #[must_use]
    pub fn produce_pairs_with_detail<W>(
        mut self,
        decide: impl Fn(
                &mut ProducerReads<'_, W>,
                EndRef<W::Left>,
                EndRef<W::Right>,
            ) -> Result<Option<OpenOf<W::Row>>, Unproduced<W::Refusal>>
            + Send
            + Sync
            + 'static,
        detail: impl Fn(&mut ProducerReads<'_, W::Detail>, EndRef<W::Left>, EndRef<W::Right>, &OpenOf<W::Row>) -> Result<DetailOf<W::Row>, Unproduced<DetailRefusalOf<W::Row>>>
            + Send
            + Sync
            + 'static,
    ) -> Self
    where
        W: WorthPairProducer,
        P: Declares<PairProducer, W> + Declares<Settled, W::Row>,
    {
        self.bindings().settlement.pairs::<W>(decide, detail);
        self
    }

    /// Install a declared release for commit-time settlement on every subject.
    #[must_use]
    pub fn fold<F:worth_query_decl::lowering::WorthFold<Audience=worth_query_decl::lowering::ReleasedFold>>(mut self)->Self
    where P:Declares<worth_query_decl::lowering::Fold,F> {
        self.bindings().settlement.fold::<F>();
        self
    }

    /// Registers `produce` as required producer `W`, settled over every
    /// row of its subject inside each commit that changes what it reads. Its
    /// refusal refuses that commit.
    #[must_use]
    pub fn produce<W>(
        mut self,
        produce: impl Fn(&mut ProducerReads<'_, W>, <W::Subject as WorthSubject>::Ref) -> Result<W::Output, Unproduced<W::Refusal>>
            + Send
            + Sync
            + 'static,
    ) -> Self
    where
        W: worth_query_decl::lowering::SettledProducer<Door = worth_query_decl::lowering::Scalar>,
        P: Declares<Producer, W> + Declares<Entity, <W::Subject as WorthSubject>::Input>,
    {
        self.bindings().settlement.register::<W>(produce);
        self
    }

    /// Install one pure calculation declared by `shares(Q)`. The function
    /// receives only its canonical input and the invoking settlement's work.
    /// Return deterministic refusals in Q::Output. A stop never supplies a value.
    #[must_use]
    pub fn shared_eval<Q: worth_query_decl::lowering::WorthShared>(
        mut self, evaluate: fn(&Q, &crate::Work) -> Result<Q::Output, ProducerStop>,
    ) -> Self {
        self.bindings().settlement.register_shared::<Q>(evaluate);
        self
    }

    /// Registers a required producer returning both a scalar and the complete
    /// keyed set of its declared tables for each subject.
    #[must_use]
    pub fn produce_rows<W>(
        mut self,
        produce: impl Fn(
                &mut ProducerReads<'_, W>,
                <W::Subject as WorthSubject>::Ref,
                &mut crate::RowSet<W>,
            ) -> Result<W::Output, Unproduced<W::Refusal>>
            + Send
            + Sync
            + 'static,
    ) -> Self
    where
        W: worth_query_decl::lowering::SettledProducer<Door = worth_query_decl::lowering::RowWriter>,
        P: Declares<Producer, W> + Declares<Entity, <W::Subject as WorthSubject>::Input>,
    {
        self.bindings().settlement
            .register_rows::<W>(produce);
        self
    }

    /// Install the producer for one action's declared approval case.
    /// The callback receives only the declared reads, typed subject and canonical input.
    #[must_use]
    pub fn approval_case<A: Approves>(
        mut self,
        produce: impl for<'read> Fn(
            &crate::Confined<'read, P, A::Case>,
            worth_query_decl::EntityRef<<A::Case as WorthApprovalCase>::Subject>,
            &A,
        ) -> Result<crate::CaseOutput<'read, <A::Case as WorthApprovalCase>::Output>, Error>
            + Send + Sync + 'static,
    ) -> Self
    where
        P: Declares<Action, A> + 'static,
    {
        let cases = &mut self.bindings().installed.cases;
        let name = A::ACTION.name();
        let Some((_, decl)) = A::ACTION
            .approval_case()
            .filter(|(case, _)| *case == std::any::TypeId::of::<A::Case>())
        else {
            cases.invalid = Some(name);
            return self;
        };
        let run: crate::home::CaseProducer = Arc::new(move |core, view, action, slots, seal| {
            let input = A::from_slots(slots)?;
            let fenced = crate::home::Fenced {
                posture: view.posture()?.into(),
                view: view.with_deadlines(None),
            };
            crate::PinnedSnapshot::<P>::side(core, fenced, view.audience().into())
                .evaluate_case::<A::Case>(decl, action, slots, seal, |reads, subject| {
                    produce(reads, subject, &input)
                })
        });
        if cases.producers.insert(name, (A::ACTION, run)).is_some() {
            cases.invalid = Some(name);
        }
        self
    }

    /// Installs the one check of supplied answer `A`. It runs inside the
    /// commit that would land a value, whether a person or a job supplies it,
    /// and sees the question's own output, the value and the uploads bound to
    /// it, never a row or a clock. [`AnswerRejection::refused`] lands nothing
    /// and names the declared reason; charging `Work` lets a budget or a
    /// cancellation stop it, which refuses nothing and leaves the question open.
    /// Opening refuses a supplied answer with no check, or with two.
    ///
    /// [`AnswerRejection::refused`]: crate::AnswerRejection::refused
    #[must_use]
    pub fn admit_answer<A>(
        mut self,
        check: impl Fn(
                &worth_query_decl::lowering::QuestionOf<A>,
                &A::Value,
                &crate::UploadedParts<'_, A>,
                &crate::Work,
            ) -> Result<(), crate::AnswerRejection<worth_query_decl::lowering::RefusalOf<A>>>
            + Send
            + Sync
            + 'static,
    ) -> Self
    where
        A: worth_query_decl::lowering::WorthAnswer,
        P: Declares<Entity, A>,
    {
        self.bindings().installed.answers.register::<A>(check);
        self
    }

    /// Registers `handler` as what declared action `A` does each time a
    /// schedule defined with [`Draft::schedule`] fires it: one commit, as
    /// the principal that defined the schedule, writing only the rows `A`
    /// declares. Opening refuses a second handler for the same action,
    /// including one registered through another part.
    #[must_use]
    pub fn on_schedule<A>(
        mut self,
        handler: impl Fn(&mut Draft<'_, P, A>, &Occurrence) -> Result<(), Error> + Send + Sync + 'static,
    ) -> Self
    where
        A: WorthAction<Basis = worth_query_decl::lowering::Latest>,
        P: Declares<Action, A> + 'static,
    {
        self.bindings().schedules.register::<P, A>(handler);
        self
    }
}
