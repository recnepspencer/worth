use worth_home::Occurrence;
use worth_query_decl::{
    lowering::EndRef, lowering::OpenOf, Action, Approves, Declares, Entity, PairProducer, Producer,
    Settled, WorthAction, WorthApprovalCase, WorthPairProducer, WorthSettledRow, WorthSubject,
};
use worth_query_host::{Confined, Demanded, Draft, Error, Home, Work};
use worth_query_runtime::{
    AnswerRejection, CaseCallback, CaseOutput, RuntimeCaseBuilder, RuntimeHome,
    RuntimeRecipeBuilder, UploadedParts,
};
use worth_query_settle::{PathStep, ProducerReads, ProducerStop, Reached, RowSet, Unproduced};

use super::PairDetail;

struct CaseFn<F>(F);

impl<P: 'static, A: Approves, F> CaseCallback<P, A, Home<P>> for CaseFn<F>
where
    F: for<'r> Fn(
            &Confined<'r, P, A::Case>,
            worth_id::EntityId,
            &A,
        ) -> Result<CaseOutput<'r, <A::Case as WorthApprovalCase>::Output>, Error>
        + Send
        + Sync
        + 'static,
{
    fn call<'r>(
        &self,
        reads: &<Home<P> as RuntimeCaseBuilder<P, A>>::Confined<'r>,
        id: worth_id::EntityId,
        input: &A,
    ) -> Result<CaseOutput<'r, <A::Case as WorthApprovalCase>::Output>, Error> {
        (self.0)(reads, id, input)
    }
}

registrations! {
    // Typed declarations need no user-supplied closure. Visiting a part
    // again shares the registry keyed by its program-wide declaration.
    pub(super) fn register_derived(mut self) -> Self {
        self.bindings().settlement.register_reductions::<P>();
        <Home<P> as RuntimeHome<P>>::register_part_folds(&mut self.bindings().installed.recipes);
        self
    }

    /// Settle one row per reached path. Returning None prunes the subtree.
    #[must_use]
    pub fn bind_path_producer<W>(
        mut self,
        decide: impl Fn(
                &mut ProducerReads<'_, W>,
                PathStep<'_, W>,
            ) -> Result<Option<Reached<W>>, Unproduced<W::Refusal>>
            + Send
            + Sync
            + 'static,
    ) -> Self
    where
        W: worth_query_decl::WorthPathProducer<
            Row: worth_query_decl::WorthSettledRow<Detail = worth_query_decl::NoDetail>,
        >,
        P: Declares<worth_query_decl::PathProducer, W>
            + Declares<worth_query_decl::Settled, W::Row>
            + Declares<Entity, W::Step>,
    {
        self.bindings().settlement.paths::<W>(decide);
        self
    }

    /// Settle one row per matching pair. Supply `()` for `NoDetail`, or a boxed
    /// callback for a `Detailed<T, R>` restricted field. Its inputs follow the
    /// rules of the payload's own policy. Its refusal is stored inside the
    /// payload, so a reader without that right cannot tell it ran.
    #[must_use]
    pub fn bind_pair_producer<W>(
        mut self,
        decide: impl Fn(
                &mut ProducerReads<'_, W>,
                EndRef<W::Left>,
                EndRef<W::Right>,
            ) -> Result<Option<OpenOf<W::Row>>, Unproduced<W::Refusal>>
            + Send
            + Sync
            + 'static,
        detail: <<W::Row as WorthSettledRow>::Detail as PairDetail<W>>::Handler,
    ) -> Self
    where
        W: WorthPairProducer,
        <W::Row as WorthSettledRow>::Detail: PairDetail<W>,
        P: Declares<PairProducer, W> + Declares<Settled, W::Row>,
    {
        <<W::Row as WorthSettledRow>::Detail as PairDetail<W>>::install(
            &mut self.bindings().settlement,
            decide,
            detail,
        );
        self
    }

    /// Install a declared release for commit-time settlement on every subject.
    #[must_use]
    pub fn bind_released_fold<
        F: worth_query_decl::WorthFold<Audience = worth_query_decl::lowering::ReleasedFold>,
    >(
        mut self,
    ) -> Self
    where
        P: Declares<worth_query_decl::Fold, F>,
    {
        self.bindings().settlement.fold::<F>();
        self
    }

    /// Registers `produce` as required producer `W`, settled over every
    /// row of its subject inside each commit that changes what it reads. Its
    /// refusal refuses that commit.
    #[must_use]
    pub fn bind_producer<W>(
        mut self,
        produce: impl Fn(
                &mut ProducerReads<'_, W>,
                <W::Subject as WorthSubject>::Ref,
            ) -> Result<W::Output, Unproduced<W::Refusal>>
            + Send
            + Sync
            + 'static,
    ) -> Self
    where
        W: worth_query_decl::SettledProducer<Door = worth_query_decl::lowering::Scalar>,
        P: Declares<Producer, W> + Declares<Entity, <W::Subject as WorthSubject>::Input>,
    {
        self.bindings().settlement.register::<W>(produce);
        self
    }

    /// Install one pure calculation declared by `shares(Q)`. The function
    /// receives only its canonical input and the invoking settlement's work.
    /// Return deterministic refusals in `Q::Output`. A stop never supplies a value.
    #[must_use]
    pub fn bind_shared<Q: worth_query_decl::WorthShared>(
        mut self,
        evaluate: fn(&Q, &Work) -> Result<Q::Output, ProducerStop>,
    ) -> Self {
        self.bindings().settlement.register_shared::<Q>(evaluate);
        self
    }

    /// Registers a required producer returning both a scalar and the complete
    /// keyed set of its declared tables for each subject.
    #[must_use]
    pub fn bind_row_producer<W>(
        mut self,
        produce: impl Fn(
                &mut ProducerReads<'_, W>,
                <W::Subject as WorthSubject>::Ref,
                &mut RowSet<W>,
            ) -> Result<W::Output, Unproduced<W::Refusal>>
            + Send
            + Sync
            + 'static,
    ) -> Self
    where
        W: worth_query_decl::SettledProducer<Door = worth_query_decl::lowering::RowWriter>,
        P: Declares<Producer, W> + Declares<Entity, <W::Subject as WorthSubject>::Input>,
    {
        self.bindings().settlement.register_rows::<W>(produce);
        self
    }

    /// Install the producer for one action's declared approval case.
    /// The callback receives only the declared reads, subject and canonical input.
    ///
    /// ```
    /// use worth_query_decl::{
    ///     worth_program, Ability, BranchAuthorization, EntityRef, QuorumExpr, RebacPolicy,
    ///     WorthAction, WorthApprovalCase, WorthEntity,
    /// };
    /// use worth_query_host::{Error, SnapshotRead};
    /// use worth_query_open::HomeBuilder;
    ///
    /// #[derive(WorthEntity)]
    /// #[worth(name = "shop.item")]
    /// pub struct Item { price: i64, note: u64 }
    /// #[derive(WorthEntity)]
    /// #[worth(name = "shop.quote")]
    /// pub struct Quote { price: i64 }
    /// #[derive(WorthApprovalCase)]
    /// #[worth(name = "shop.quote_of", subject = Item, reads(Item::PRICE), output = Quote)]
    /// pub struct QuoteOf;
    /// const ONE: QuorumExpr = QuorumExpr::AtLeast {
    ///     count: std::num::NonZeroU8::MIN,
    ///     ability: Ability::Approve,
    ///     distinct_from_authors: true,
    /// };
    /// #[derive(WorthAction)]
    /// #[worth(name = "shop.sell", writes(Item), quorum = ONE, approves = QuoteOf)]
    /// pub struct Sell {}
    /// worth_program! {
    ///     pub struct Shop;
    ///     name: "shop", entities: [Item], actions: [Sell],
    ///     authorization: BranchAuthorization::all_from(RebacPolicy::new()),
    /// }
    /// fn install(builder: HomeBuilder<Shop>) -> HomeBuilder<Shop> {
    ///     builder.bind_case::<Sell>(|reads, id, _| {
    ///         let price = reads.field(EntityRef::new(id)?, Item::PRICE)?
    ///             .present().ok_or_else(|| Error::not_found_entity(id))?;
    ///         Ok(reads.case(Quote { price }))
    ///     })
    /// }
    /// ```
    #[must_use]
    pub fn bind_case<A: Approves>(
        mut self,
        produce: impl for<'read> Fn(
                &Confined<'read, P, A::Case>,
                worth_id::EntityId,
                &A,
            ) -> Result<
                CaseOutput<'read, <A::Case as WorthApprovalCase>::Output>,
                Error,
            > + Send
            + Sync
            + 'static,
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
        let producer = <Home<P> as RuntimeCaseBuilder<P, A>>::build_case(decl, CaseFn(produce));
        if cases.producers.insert(name, (A::ACTION, producer)).is_some() {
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
    #[must_use]
    pub fn bind_answer_check<A>(
        mut self,
        check: impl Fn(
                &worth_query_decl::QuestionOf<A>,
                &A::Value,
                &UploadedParts<'_, A>,
                &Work,
            ) -> Result<(), AnswerRejection<worth_query_decl::lowering::RefusalOf<A>>>
            + Send
            + Sync
            + 'static,
    ) -> Self
    where
        A: worth_query_decl::WorthAnswer,
        P: Declares<Entity, A>,
    {
        self.bindings().installed.answers.register::<A>(check);
        self
    }

    /// Registers `handler` as what declared action `A` does each time a
    /// schedule defined with `OpsDraftExt::schedule` fires it: one commit, as
    /// the principal that defined the schedule, writing only the rows `A`
    /// declares. Opening refuses a second handler for the same action,
    /// including one registered through another part.
    #[must_use]
    pub fn bind_schedule<A>(
        mut self,
        handler: impl Fn(&mut Draft<'_, P, A>, &Occurrence) -> Result<(), Error> + Send + Sync + 'static,
    ) -> Self
    where
        A: WorthAction<Basis = worth_query_decl::Latest>,
        P: Declares<Action, A> + 'static,
    {
        self.bindings().schedules.register::<Home<P>, P, A>(handler);
        self
    }

    /// Installs the one implementation of question `W`, reading only through
    /// the [`Confined`] it is handed. An answer is reused until something it
    /// read, or the answer to a question it asked, moves. Change `W`'s version
    /// when the meaning of its answer changes. Opening refuses a declared
    /// question without an implementation, or with two.
    #[must_use]
    pub fn bind_recipe<W: worth_query_decl::WorthRecipe>(
        mut self,
        answer: impl Fn(&Confined<'_, P, W>, &W::Question) -> Result<W::Output, Demanded<W::Refusal>>
            + Send
            + Sync
            + 'static,
    ) -> Self
    where
        P: Declares<Producer, W> + 'static,
    {
        let recipe = <Home<P> as RuntimeRecipeBuilder<P, W>>::build_recipe(answer);
        self.bindings().installed.recipes.install(recipe);
        self
    }
}
