//! Compute, fold, memo-persistence, and pin-inspection runtime trait
//! implementations for `PinnedSnapshot` and `PreviewSnapshot`.

use std::sync::Arc;

use worth_exec::Work;
use worth_id::EntityId;
use worth_query_decl::lowering::{
    Declares, Entity, FamilyAnswer, Fold, FoldSubject, Naming, Producer, ReaderFold, Reduced,
    ReleasedFold, WorthAnswer, WorthEntity, WorthFold, WorthNamingScheme, WorthRecipe, WorthRow,
};
use worth_query_decl::{Answer, EntityRef, NamedRef};
use worth_query_runtime::{Core, DisclosureFingerprint, Error, RuntimeComputeOps, WalkRelation};
use worth_relational::ClassOwner;

use crate::read::{JobContext, MemoWriter, PinnedSnapshot, PreviewSnapshot, Standing, Walk};

impl<P> RuntimeComputeOps<P> for PinnedSnapshot<P> {
    type Walk<E> = Walk<E>;
    type Standing<A: WorthAnswer> = Standing<A>;

    fn runtime_standing<A: WorthAnswer>(
        &self,
        work: &Work,
        row: EntityRef<A>,
    ) -> Result<Option<Self::Standing<A>>, Error>
    where
        P: Declares<Entity, A> + Declares<Producer, A::Question>,
    {
        self.standing_with_work(row, work)
    }

    fn runtime_ask<W: WorthRecipe>(
        &self,
        work: &Work,
        question: &W::Question,
    ) -> Result<Answer<W::Output, W::Refusal>, Error>
    where
        P: Declares<Producer, W>,
    {
        JobContext::<P>::new(&self.inner, self, work).ask::<W>(question)
    }

    fn runtime_ask_each<W: WorthRecipe>(
        &self,
        work: &Work,
        questions: &[W::Question],
    ) -> Result<Vec<Answer<W::Output, W::Refusal>>, Error>
    where
        P: Declares<Producer, W>,
    {
        JobContext::<P>::new(&self.inner, self, work).ask_each::<W>(questions)
    }

    fn runtime_fold<F: WorthFold<Audience = ReaderFold>>(
        &self,
        work: &Work,
        root: EntityRef<FoldSubject<F>>,
    ) -> Result<Reduced<F::Summary>, Error>
    where
        P: Declares<Fold, F>,
    {
        JobContext::<P>::new(&self.inner, self, work).fold::<F>(root)
    }

    fn runtime_persist_ask<W: WorthRecipe>(
        &self,
        core: &Arc<Core>,
        work: &Work,
        question: &W::Question,
    ) -> Result<Answer<W::Output, W::Refusal>, Error>
    where
        P: Declares<Producer, W>,
    {
        let job = JobContext::<P>::new(&self.inner, self, work);
        MemoWriter::<P>::from_core(core).persist_answer::<W>(&job, question)
    }

    fn runtime_persist_fold<F: WorthFold<Audience = ReaderFold>>(
        &self,
        core: &Arc<Core>,
        work: &Work,
        root: EntityRef<FoldSubject<F>>,
    ) -> Result<Reduced<F::Summary>, Error>
    where
        P: Declares<Fold, F>,
    {
        let job = JobContext::<P>::new(&self.inner, self, work);
        MemoWriter::<P>::from_core(core).persist_fold::<F>(&job, root)
    }

    fn runtime_released_fold<F: WorthFold<Audience = ReleasedFold>>(
        &self,
        root: EntityRef<FoldSubject<F>>,
    ) -> Result<Option<F::Summary>, Error>
    where
        P: Declares<Fold, F>,
    {
        self.released_fold_inner::<F>(root)
    }

    fn runtime_component<E: WorthEntity>(
        &self,
        from: EntityRef<E>,
        relations: &[WalkRelation<P, E>],
        rows: usize,
        edges: usize,
    ) -> Result<Self::Walk<E>, Error>
    where
        P: Declares<Entity, E>,
    {
        self.component_inner(from, relations, rows, edges)
    }

    fn runtime_named<S: WorthNamingScheme<Target: WorthEntity>>(
        &self,
        row: EntityRef<S::Target>,
    ) -> Result<NamedRef<S>, Error>
    where
        P: Declares<Naming, S> + Declares<Entity, S::Target>,
    {
        self.named_inner::<S>(row)
    }

    fn runtime_disclosure_fingerprint(&self) -> Result<DisclosureFingerprint, Error> {
        self.disclosure_fingerprint_inner()
    }

    fn runtime_has_unrestricted_read_disclosure(&self) -> Result<bool, Error> {
        self.has_unrestricted_read_disclosure_inner()
    }

    fn runtime_class_owner(&self, entity: EntityId) -> Result<ClassOwner, Error> {
        self.class_owner_inner(entity)
    }

    fn runtime_answer_family<A: FamilyAnswer>(
        &self,
        row: EntityRef<A>,
    ) -> Result<Option<(bool, worth_value::RawBytes)>, Error>
    where
        P: Declares<Entity, A>,
    {
        self.answer_family_inner(row)
    }

    fn runtime_core_ref(&self) -> Result<Arc<Core>, Error> {
        Ok(self.inner.pinned()?.core.clone())
    }
}

impl<P> RuntimeComputeOps<P> for PreviewSnapshot<'_, P> {
    type Walk<E> = Walk<E>;
    type Standing<A: WorthAnswer> = Standing<A>;

    fn runtime_standing<A: WorthAnswer>(
        &self,
        _work: &Work,
        _row: EntityRef<A>,
    ) -> Result<Option<Self::Standing<A>>, Error>
    where
        P: Declares<Entity, A> + Declares<Producer, A::Question>,
    {
        Err(Error::unsupported(
            A::ROW_NAME,
            "standing requires a published PinnedSnapshot",
        ))
    }

    fn runtime_ask<W: WorthRecipe>(
        &self,
        work: &Work,
        question: &W::Question,
    ) -> Result<Answer<W::Output, W::Refusal>, Error>
    where
        P: Declares<Producer, W>,
    {
        JobContext::<P, Self>::new(self.settled, self, work).ask::<W>(question)
    }

    fn runtime_ask_each<W: WorthRecipe>(
        &self,
        work: &Work,
        questions: &[W::Question],
    ) -> Result<Vec<Answer<W::Output, W::Refusal>>, Error>
    where
        P: Declares<Producer, W>,
    {
        JobContext::<P, Self>::new(self.settled, self, work).ask_each::<W>(questions)
    }

    fn runtime_fold<F: WorthFold<Audience = ReaderFold>>(
        &self,
        work: &Work,
        root: EntityRef<FoldSubject<F>>,
    ) -> Result<Reduced<F::Summary>, Error>
    where
        P: Declares<Fold, F>,
    {
        JobContext::<P, Self>::new(self.settled, self, work).fold::<F>(root)
    }

    fn runtime_persist_ask<W: WorthRecipe>(
        &self,
        _core: &Arc<Core>,
        _work: &Work,
        _question: &W::Question,
    ) -> Result<Answer<W::Output, W::Refusal>, Error>
    where
        P: Declares<Producer, W>,
    {
        Err(Error::unsupported(
            W::PRODUCER.name(),
            "memo persistence requires a published PinnedSnapshot",
        ))
    }

    fn runtime_persist_fold<F: WorthFold<Audience = ReaderFold>>(
        &self,
        _core: &Arc<Core>,
        _work: &Work,
        _root: EntityRef<FoldSubject<F>>,
    ) -> Result<Reduced<F::Summary>, Error>
    where
        P: Declares<Fold, F>,
    {
        Err(Error::unsupported(
            F::FOLD.name(),
            "memo persistence requires a published PinnedSnapshot",
        ))
    }

    fn runtime_released_fold<F: WorthFold<Audience = ReleasedFold>>(
        &self,
        _root: EntityRef<FoldSubject<F>>,
    ) -> Result<Option<F::Summary>, Error>
    where
        P: Declares<Fold, F>,
    {
        Err(Error::unsupported(
            F::FOLD.name(),
            "released_fold requires a published PinnedSnapshot",
        ))
    }

    fn runtime_component<E: WorthEntity>(
        &self,
        _from: EntityRef<E>,
        _relations: &[WalkRelation<P, E>],
        _rows: usize,
        _edges: usize,
    ) -> Result<Self::Walk<E>, Error>
    where
        P: Declares<Entity, E>,
    {
        Err(Error::unsupported(
            E::ROW_NAME,
            "component walk requires a published PinnedSnapshot",
        ))
    }

    fn runtime_named<S: WorthNamingScheme<Target: WorthEntity>>(
        &self,
        _row: EntityRef<S::Target>,
    ) -> Result<NamedRef<S>, Error>
    where
        P: Declares<Naming, S> + Declares<Entity, S::Target>,
    {
        Err(Error::unsupported(
            <S::Target as WorthRow>::ROW_NAME,
            "named requires a published PinnedSnapshot",
        ))
    }

    fn runtime_disclosure_fingerprint(&self) -> Result<DisclosureFingerprint, Error> {
        Err(Error::unsupported(
            "disclosure",
            "disclosure_fingerprint requires a published PinnedSnapshot",
        ))
    }

    fn runtime_has_unrestricted_read_disclosure(&self) -> Result<bool, Error> {
        Err(Error::unsupported(
            "disclosure",
            "has_unrestricted_read_disclosure requires a published PinnedSnapshot",
        ))
    }

    fn runtime_class_owner(&self, _entity: EntityId) -> Result<ClassOwner, Error> {
        Err(Error::unsupported(
            "class_owner",
            "class_owner requires a published PinnedSnapshot",
        ))
    }

    fn runtime_answer_family<A: FamilyAnswer>(
        &self,
        _row: EntityRef<A>,
    ) -> Result<Option<(bool, worth_value::RawBytes)>, Error>
    where
        P: Declares<Entity, A>,
    {
        Err(Error::unsupported(
            "answer_family",
            "answer_family requires a published PinnedSnapshot",
        ))
    }

    fn runtime_core_ref(&self) -> Result<Arc<Core>, Error> {
        Ok(self.settled.pinned()?.core.clone())
    }
}
