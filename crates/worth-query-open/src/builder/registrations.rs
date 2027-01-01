use worth_query_decl::lowering::{
    Action, Declares, EndRef, Entity, Fold, NoDetail, OpenOf, PairProducer, PathProducer, Producer,
    QuestionOf, QuestionSpec, RefusalOf, ReleasedFold, RowWriter, Scalar, Settled, SettledProducer,
    WorthAnswer, WorthFold, WorthPairProducer, WorthPathProducer, WorthSettledRow, WorthShared,
    WorthSubject,
};
use worth_query_host::{Demanded, Home, Reads, Work};
use worth_query_runtime::{AnswerRejection, RuntimeHome, RuntimeRecipeBuilder, UploadedParts};
use worth_query_settle::{PathStep, ProducerReads, ProducerStop, Reached, RowSet, Unproduced};

use super::PairDetail;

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
        W: WorthPathProducer<Row: WorthSettledRow<Detail = NoDetail>>,
        P: Declares<PathProducer, W> + Declares<Settled, W::Row> + Declares<Entity, W::Step>,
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
    pub fn bind_released_fold<F: WorthFold<Audience = ReleasedFold>>(mut self) -> Self
    where
        P: Declares<Fold, F>,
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
        W: SettledProducer<Door = Scalar>,
        P: Declares<Producer, W> + Declares<Entity, <W::Subject as WorthSubject>::Input>,
    {
        self.bindings().settlement.register::<W>(produce);
        self
    }

    /// Install one pure calculation declared by `shares(Q)`. The function
    /// receives only its canonical input and the invoking settlement's work.
    /// Return deterministic refusals in `Q::Output`. A stop never supplies a value.
    #[must_use]
    pub fn bind_shared<Q: WorthShared>(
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
        W: SettledProducer<Door = RowWriter>,
        P: Declares<Producer, W> + Declares<Entity, <W::Subject as WorthSubject>::Input>,
    {
        self.bindings().settlement.register_rows::<W>(produce);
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
                &QuestionOf<A>,
                &A::Value,
                &UploadedParts<'_, A>,
                &Work,
            ) -> Result<(), AnswerRejection<RefusalOf<A>>>
            + Send
            + Sync
            + 'static,
    ) -> Self
    where
        A: WorthAnswer,
        P: Declares<Entity, A>,
    {
        self.bindings().installed.answers.register::<A>(check);
        self
    }

    /// Registers installed scheduled action `A` as what runs each time a
    /// schedule defined with `OpsDraftExt::schedule` fires it: one commit, as
    /// the principal that defined the schedule, writing only the rows `A`
    /// declares. Opening refuses a second handler for the same action,
    /// including one registered through another part.
    #[must_use]
    pub fn bind_schedule<A>(mut self) -> Self
    where
        A: worth_query_host::ScheduledAction<P>,
        P: Declares<Action, A> + 'static,
    {
        let resources = self.resources_cell();
        self.bindings()
            .schedules
            .register::<Home<P>, P, A>(resources, A::apply_scheduled);
        self
    }

    /// Installs the one implementation of question `W`, reading only through
    /// the [`Reads`] it is handed. An answer is reused until something it
    /// read, or the answer to a question it asked, moves. Change `W`'s version
    /// when the meaning of its answer changes. Opening refuses a declared
    /// question without an implementation, or with two.
    #[must_use]
    pub fn bind_recipe<W: QuestionSpec>(
        mut self,
        answer: impl Fn(&Reads<'_, P, W>, &W::Question) -> Result<W::Output, Demanded<W::Refusal>>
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
