//! A read records each observation on the request snapshot.

use worth_exec::Work;
use worth_query_decl::lowering::{
    AllOpen, ClassChild, FieldId, ReductionDecl, RowSelection, WorthEntity, WorthKey, WorthRow,
};
use worth_query_decl::EntityRef;
use worth_relational::FieldSelection;

use super::super::PinnedCore;
use crate::home::Call;
use crate::{Demanded, Error};

/// A direct function read has no installed producer or declared refusal.
pub enum FunctionRead {}

/// Read-only access to one snapshot. Direct functions and installed questions
/// discover rows as they run. An explicit memo ceiling still limits fields.
/// Approvals retain their declared inputs.
pub struct Reads<'s, P = (), W = FunctionRead> {
    pub(crate) inner: Recording<'s>,
    pub(super) program: std::marker::PhantomData<fn(P, W) -> (P, W)>,
}

#[derive(Clone, Copy)]
pub struct Recording<'s> {
    pub(super) call: &'s Call<'s>,
    pub(super) snapshot: &'s PinnedCore,
    pub(super) reads: &'s Footprint,
}

/// The reads one declaration admits.
#[derive(Default)]
pub(super) struct Footprint {
    pub(super) dynamic: bool,
    pub(super) recipe: &'static str,
    pub(super) rows: Vec<&'static str>,
    pub(super) reductions: Vec<ReductionDecl>,
    pub(super) outputs: Vec<&'static str>,
    /// The only fields it reads, under a declared field ceiling.
    pub(super) fields: Option<&'static [FieldId]>,
}

impl Footprint {
    pub(super) fn of(decl: worth_query_decl::lowering::ProducerDecl) -> Self {
        let inputs = decl.inputs();
        Self {
            recipe: decl.name(),
            dynamic: decl.is_asked(),
            rows: inputs.rows,
            outputs: inputs.upstream,
            reductions: inputs.reductions,
            fields: decl.memo_footprint().map(|ceiling| ceiling.fields()),
        }
    }
}

impl<'a, P, W> Reads<'a, P, W> {
    #[inline]
    pub(super) fn new(inner: Recording<'a>) -> Self {
        Self {
            inner,
            program: std::marker::PhantomData,
        }
    }

    /// The same reads, for a domain crate that names only its own part.
    #[inline]
    pub fn part<M: worth_query_decl::lowering::WorthPart>(&self) -> Reads<'a, M, W>
    where
        P: worth_query_decl::lowering::Contains<M>,
    {
        Reads::new(self.inner)
    }

    /// Lends the work of the request asking this question, for a callback
    /// that charges its own computation. A stop it met ends this recipe and
    /// every one around it, whatever `run` answers.
    pub fn with_work<T, R>(
        &self,
        run: impl FnOnce(&Reads<'_, P, W>, &Work) -> Result<T, Demanded<R>>,
    ) -> Result<T, Demanded<R>> {
        let call = self.inner.call;
        call.running().map_err(Demanded::Stopped)?;
        let answer = run(self, call.work);
        call.running().map_err(Demanded::Stopped)?;
        call.ended(answer)
    }
}

impl Recording<'_> {
    /// Refuses a read of a whole `row` the recipe does not declare, or of
    /// any under a field ceiling.
    pub(super) fn admit(&self, row: &'static str) -> Result<(), Error> {
        self.admit_source(row, self.reads.fields.is_none())
    }

    pub(super) fn admit_fields(&self, row: &'static str, indices: &[usize]) -> Result<(), Error> {
        let within = self.reads.fields.is_none_or(|fields| {
            (indices.iter()).all(|&i| fields.iter().any(|f| f.row() == row && f.index() == i))
        });
        self.admit_source(row, within)
    }

    pub(super) fn admit_source(&self, row: &'static str, allowed: bool) -> Result<(), Error> {
        match allowed && (self.reads.dynamic || self.reads.rows.contains(&row)) {
            true => Ok(()),
            false => Err(self.outside(row)),
        }
    }

    pub(crate) fn outside(&self, row: &'static str) -> Error {
        worth_query_runtime::error_from_inner(worth_query_runtime::ErrorInner::OutsideFootprint {
            reading: self.reads.recipe,
            reduction: None,
            row,
        })
    }

    pub(in crate::read) fn get_row<E: AllOpen>(
        &self,
        id: EntityRef<E>,
    ) -> Result<Option<E>, Error> {
        self.whole::<E, _>(id, || self.snapshot.get_row(id))
    }

    pub(in crate::read) fn row<E: AllOpen>(&self, id: EntityRef<E>) -> Result<E, Error> {
        self.whole::<E, _>(id, || self.snapshot.row(id))
    }

    pub(in crate::read) fn view<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<E::View, Error> {
        self.whole::<E, _>(id, || self.snapshot.view(id))
    }

    pub(in crate::read) fn get_view<E: WorthEntity>(
        &self,
        id: EntityRef<E>,
    ) -> Result<Option<E::View>, Error> {
        self.whole::<E, _>(id, || self.snapshot.get_view(id))
    }

    /// Reads one whole row, recorded first so that its absence counts too.
    fn whole<E: WorthEntity, T>(
        &self,
        id: EntityRef<E>,
        read: impl FnOnce() -> Result<T, Error>,
    ) -> Result<T, Error> {
        self.call.read(|| {
            self.admit(E::ROW_NAME)?;
            self.observe_row(id.id(), FieldSelection::Whole);
            self.record_row(id.id());
            read()
        })
    }

    pub(in crate::read) fn exists<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<bool, Error> {
        self.call.read(|| {
            self.observe_fields(id.id(), &[])?;
            self.snapshot.exists(id)
        })
    }

    pub(crate) fn get_child<E: ClassChild>(
        &self,
        owner: EntityRef<E::Owner>,
        key: &E::Key,
    ) -> Result<Option<EntityRef<E>>, Error>
    where
        E::Key: WorthKey,
    {
        self.call.read(|| {
            let encoded = WorthKey::encode_key(key)?;
            let table = E::ENTITY.table();
            let id = worth_relational::class_child_id(table, owner.id(), encoded.as_bytes());
            let id = EntityRef::new(id)?;
            self.observe_fields(id.id(), &[])?;
            Ok(self.snapshot.exists(id)?.then_some(id))
        })
    }

    pub(crate) fn project<M: RowSelection>(&self, id: EntityRef<M::Of>) -> Result<M, Error> {
        self.call.read(|| {
            self.observe_fields(id.id(), M::FIELDS)?;
            self.snapshot.project::<M>(id)
        })
    }

    pub(crate) fn project_many<M: RowSelection>(
        &self,
        refs: &[EntityRef<M::Of>],
    ) -> Result<Vec<(EntityRef<M::Of>, M)>, Error> {
        self.call.read(|| {
            self.admit_fields(M::Of::ROW_NAME, M::FIELDS)?;
            for id in refs {
                self.observe_fields(id.id(), M::FIELDS)?;
            }
            self.snapshot.project_many::<M>(refs)
        })
    }
}

impl PinnedCore {
    /// Run a watch through the same recording and confinement boundary as
    /// a recipe. Program membership bounds its reads. No answer is cached.
    pub(crate) fn record_watch<P, T>(
        &self,
        evaluate: impl FnOnce(&Reads<'_, P, worth_query_decl::lowering::Transition>) -> Result<T, Error>,
    ) -> Result<(Result<T, Error>, Option<worth_relational::RecordedReads>), Error> {
        use crate::home::Evidence;
        use std::{cell::RefCell, sync::Arc};
        let pinned = &self.pinned;
        let core = &pinned.core;
        let (posture, view) = pinned.disclosed()?;
        let snapshot = PinnedCore {
            pinned: Arc::new(pinned.for_producer(posture, &view)),
        };
        let program = &core.program;
        let reads = Footprint {
            dynamic: false,
            recipe: "watch",
            rows: program
                .entities()
                .map(|e| e.name())
                .chain(program.parts().settled.iter().map(|r| r.name()))
                .chain(program.relations().iter().map(|r| r.name()))
                .collect(),
            reductions: program.parts().reductions.to_vec(),
            outputs: program.parts().producers.iter().map(|p| p.name()).collect(),
            fields: None,
        };
        let work = core.issue_work(
            core.execution_profile().live_budget(),
            worth_exec::CancellationSource::new().token(),
        );
        let evidence = RefCell::new(Evidence::default());
        let call = Call::new(&work, (false, false), &evidence, &|_| {
            Err(Demanded::Host(Error::undeclared("watch question")))
        });
        let reader = Reads::new(Recording {
            call: &call,
            snapshot: &snapshot,
            reads: &reads,
        });
        let result = core
            .lowered
            .confinement()
            .confine(Error::from, || evaluate(&reader));
        work.require_running()?;
        if let Some(stop) = call.ended.take() {
            return Err(stop.into());
        }
        pinned.lend(snapshot.pinned.answer_views()?)?;
        let evidence = evidence.into_inner();
        let complete =
            !evidence.incomplete && evidence.session.units() <= worth_relational::MAX_READING_UNITS;
        Ok((result, complete.then(|| evidence.session.finish())))
    }
}
