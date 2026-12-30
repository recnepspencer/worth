//! One deferred batch of ordinary memo demands. The driver reconstructs
//! each authorized question from this view before looking up its answer.
//! Even a warm hit must pass that projection and the final disclosure fence.
use super::{publication::Pending, Call, Inherited, MemoWriter, PinnedSnapshot, Reading, Slot};
use crate::{schema, Error};
use std::sync::Arc;
use worth_exec::{ChargedBytes, Work};
use worth_id::EntityId;
use worth_query_decl::{
    decode_atomic, Declares, EntityRef, Fold, FoldSubject, NoRefusal, ReaderFold, ReleasedFold,
    WorthFold,
};
use worth_relational::{FoldEvidence, RelationFold};
use worth_value::{Reduced, Value};

impl<P> MemoWriter<P> {
    /// Save the entire completed fold through this home's memo writer.
    pub fn fold_persisted<F: WorthFold<Audience = ReaderFold>>(
        &self,
        pin: &PinnedSnapshot<P>,
        work: &Work,
        root: EntityRef<FoldSubject<F>>,
    ) -> Result<Reduced<F::Summary>, Error>
    where
        P: Declares<Fold, F>,
    {
        let core = self
            .core
            .upgrade()
            .ok_or(worth_relational::Error::HomeClosed)?;
        super::persisted::admit(&core, pin.pinned()?, F::FOLD.producer())?;
        pin.fold_reader::<F>(work, root.id(), true)
    }
}

impl<P> PinnedSnapshot<P> {
    /// Evaluate the visible DAG. A hidden or absent root is undisclosed.
    pub fn folded<F: WorthFold<Audience = ReaderFold>>(
        &self,
        work: &Work,
        root: EntityRef<FoldSubject<F>>,
    ) -> Result<Reduced<F::Summary>, Error>
    where
        P: Declares<Fold, F>,
    {
        self.fold_reader::<F>(work, root.id(), false)
    }

    /// Read only the bounded output already settled at this commit.
    pub fn released<F: WorthFold<Audience = ReleasedFold>>(
        &self,
        root: EntityRef<FoldSubject<F>>,
    ) -> Result<Option<F::Summary>, Error>
    where
        P: Declares<Fold, F>,
    {
        let pin = self.pinned()?;
        let decl = schema::installed_fold::<F>(&pin.core.program, true)?;
        pin.read(|view| {
            if !view.exists(root.id())? {
                return Ok(None);
            }
            let value = crate::read::access::read_output(pin, view, root.id(), decl.name())?
                .ok_or(Error::ReleaseUnavailable)?;
            decode_atomic(&value)
                .map(Some)
                .map_err(|_| Error::ReleaseUnavailable)
        })
    }

    fn fold_reader<F: WorthFold<Audience = ReaderFold>>(
        &self,
        work: &Work,
        root: EntityId,
        persist: bool,
    ) -> Result<Reduced<F::Summary>, Error> {
        let pin = self.pinned()?;
        let decl = schema::installed_fold::<F>(&pin.core.program, false)?;
        let lowered = &pin.core.lowered;
        let relation = lowered.schema.relation(decl.along().kind().get())?;
        let (nodes, lines) = schema::fold_fields(decl, |table| lowered.layout(table))?;
        let driver = RelationFold::<F>::new(relation, root)?;
        let inherited = Inherited {
            persist,
            deferred: true,
            ..Inherited::default()
        };
        crate::disclose::again(|| {
            let view = pin.view()?;
            let mut pending = Pending::default();
            let mut complete = true;
            let answer = driver.read::<Error>(&view, work, (&nodes, &lines), |id, inputs| {
                work.charge(1, ChargedBytes::default())?;
                let mut call = Call::new(work, inherited.clone(), true);
                let answer = self.inner.fold_question::<F>(id, inputs, &mut call)?;
                let evidence = call.evidence.into_inner();
                complete &= !evidence.incomplete;
                pending.merge(evidence.pending);
                Ok(Arc::new(answer))
            })?;
            work.checkpoint()?;
            pin.release_after(&view, || Ok(()))?;
            if crate::kernel::fold_save(persist, pin.is_attempt(), complete) {
                Slot::save(pin, std::mem::take(&mut pending.saves))?;
            }
            if pin.is_attempt() {
                pin.keep(std::mem::take(&mut pending.previewed));
            } else {
                let staged = pending.released(&inherited.dues);
                pin.core.memo.lock()?.record_staged(staged);
            }
            pin.release_after(&view, || Ok(answer))
        })
    }
}

impl super::PinnedCore {
    fn fold_question<F: WorthFold>(
        &self,
        id: EntityId,
        inputs: FoldEvidence<Vec<Value>, Vec<Value>, F::Summary>,
        call: &mut Call<'_>,
    ) -> Result<Reduced<F::Summary>, Error> {
        let recipe = inputs.recipe(id)?;
        let corrupt = |_| worth_relational::Error::Corrupt("fold projection");
        self.resolve::<Reduced<F::Summary>, NoRefusal, _>(
            F::FOLD.producer(),
            Reading::self_contained_untracked(&recipe),
            Some(&mut |_| {
                inputs
                    .apply::<F>(
                        |v| F::project_node(v).map_err(corrupt),
                        |v| F::project_edge(v).map_err(corrupt),
                    )
                    .map_err(|e| Error::from(e).into())
            }),
            call,
            &|cached| Ok(decode_atomic(&cached.value)?),
            std::convert::identity,
        )?
        .ok_or_else(|| worth_relational::Error::Corrupt("missing memo computation").into())
    }
}
