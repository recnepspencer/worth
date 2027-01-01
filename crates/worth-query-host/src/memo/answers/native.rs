//! A function read uses the same disclosure, recorder and release fence as
//! installed questions. Its result need not have a binary representation.
use super::recording::{Footprint, Recording};
use super::{engine, PinnedCore, ReadHead, Reads};
use crate::{Disclosed, Error};
use std::sync::Arc;
use worth_id::EntityId;
use worth_query_decl::lowering::{
    FieldRef, FieldType, ProgramScope, RowSelection, SelectedField, WorthEntity, WorthRelation,
};
use worth_query_decl::EntityRef;
use worth_relational::{EdgeDirection, RecordedRead, RecordedReads};

pub type Answer<T> = Result<T, ReadStop>;

#[derive(Debug)]
pub enum ReadStop {
    Missing(EntityId),
    Withheld(&'static str),
    Host(Error),
}

impl From<Error> for ReadStop {
    fn from(error: Error) -> Self {
        if let Some(field) = error.withheld_field() {
            return Self::Withheld(field);
        }
        if let Some(id) = error.not_found() {
            return Self::Missing(id);
        }
        Self::Host(error)
    }
}

impl From<ReadStop> for Error {
    fn from(stop: ReadStop) -> Self {
        match stop {
            ReadStop::Missing(id) => Self::not_found_entity(id),
            ReadStop::Withheld(field) => {
                worth_query_runtime::error_from_inner(worth_query_runtime::ErrorInner::Withheld {
                    field,
                })
            }
            ReadStop::Host(error) => error,
        }
    }
}

/// Only an explicit choice at the field read tolerates withheld data.
// v2-guard: law-trait
pub trait Disclose<T> {
    fn disclosed(self) -> Answer<Disclosed<T>>;
}
impl<T> Disclose<T> for Answer<T> {
    fn disclosed(self) -> Answer<Disclosed<T>> {
        match self {
            Ok(value) => Ok(Disclosed::Present(value)),
            Err(ReadStop::Withheld(_)) => Ok(Disclosed::Withheld),
            Err(other) => Err(other),
        }
    }
}

// v2-guard: law-trait
pub trait Read<P: ProgramScope> {
    type Output;
    const NAME: &'static str;
    fn run(self, reads: &Reads<'_>) -> Answer<Self::Output>;
}

// v2-guard: plain-data
pub struct Explained<T> {
    pub value: T,
    dependencies: Arc<RecordedReads>,
}
impl<T> Explained<T> {
    pub fn explain(&self) -> &[RecordedRead] {
        self.dependencies.reads()
    }
}

// v2-guard: plain-data
pub struct Refused {
    pub stop: ReadStop,
    dependencies: Option<Arc<RecordedReads>>,
}
impl Refused {
    pub fn explain(&self) -> &[RecordedRead] {
        self.dependencies
            .as_deref()
            .map_or(&[], RecordedReads::reads)
    }
}
impl std::fmt::Debug for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Refused").field("stop", &self.stop).finish()
    }
}
impl From<Error> for Refused {
    fn from(error: Error) -> Self {
        Self {
            stop: error.into(),
            dependencies: None,
        }
    }
}
impl From<Refused> for Error {
    fn from(refused: Refused) -> Self {
        refused.stop.into()
    }
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.stop {
            ReadStop::Missing(id) => write!(f, "missing row {id:?}"),
            ReadStop::Withheld(field) => write!(f, "withheld field {field}"),
            ReadStop::Host(error) => std::fmt::Display::fmt(error, f),
        }
    }
}
impl std::error::Error for Refused {}

impl<P: ProgramScope> ReadHead<P> {
    pub fn read<Q: Read<P>>(&self, query: Q) -> Result<Q::Output, Refused> {
        self.evaluate(query, false).map(|answer| answer.value)
    }

    pub fn read_with_explain<Q: Read<P>>(&self, query: Q) -> Result<Explained<Q::Output>, Refused> {
        self.evaluate(query, true)
    }

    /// Direct dependencies of an installed answer, including a domain refusal.
    pub fn explain<W: worth_query_decl::lowering::QuestionSpec>(
        &self,
        question: &W::Question,
    ) -> Result<Explained<worth_query_decl::Answer<W::Output, W::Refusal>>, Error>
    where
        P: worth_query_decl::lowering::Declares<worth_query_decl::lowering::Producer, W>,
    {
        let pinned = self.inner.pinned_arc()?;
        let encoded = super::asking::encoded::<W>(question)?;
        let settled = engine::answer(
            pinned,
            &pinned.core.admission_work(),
            &encoded,
            engine::Mode::Private { answering: false },
        )?;
        if !settled.covered || settled.cached.reads.coarsening() != 0 {
            return Err(Error::observation_capacity());
        }
        Ok(Explained {
            value: super::asking::decoded::<W>(&settled.cached.value)?,
            dependencies: settled.cached.reads.clone(),
        })
    }

    fn evaluate<Q: Read<P>>(
        &self,
        query: Q,
        explain: bool,
    ) -> Result<Explained<Q::Output>, Refused> {
        let pinned = self.inner.pinned_arc()?;
        let work = pinned.core.admission_work();
        let reads = Footprint {
            recipe: Q::NAME,
            dynamic: true,
            ..Footprint::default()
        };
        let mut pending = Some(query);
        let mode = engine::Mode::Private { answering: false };
        let computed = engine::settled(pinned, &work, mode, |engine, at, left| {
            let result = engine.execute(
                at,
                None,
                &mut |call, on| {
                    let snapshot = PinnedCore { pinned: on.clone() };
                    let context = Reads::new(Recording {
                        call,
                        snapshot: &snapshot,
                        reads: &reads,
                    });
                    let query = pending.take().ok_or_else(Error::release_unavailable)?;
                    Ok(query.run(&context))
                },
                left,
            )?;
            Ok((result, None))
        })
        .map_err(Error::from)?;
        let dependencies = Arc::new(computed.evidence.session.finish());
        if explain && (computed.evidence.incomplete || dependencies.coarsening() != 0) {
            return Err(Error::observation_capacity().into());
        }
        match computed.value {
            Ok(value) => Ok(Explained {
                value,
                dependencies,
            }),
            Err(stop) => Err(Refused {
                stop,
                dependencies: Some(dependencies),
            }),
        }
    }
}

// v2-guard: law-trait
pub trait CursorEntity: WorthEntity {
    type Cursor<'r>: Copy;
    fn cursor<'r>(at: CursorAt<'r, Self>) -> Self::Cursor<'r>;
}

/// A typed address and a borrow of the request. Constructing one does no I/O.
pub struct CursorAt<'r, E> {
    source: Recording<'r>,
    id: EntityRef<E>,
}
impl<E> Copy for CursorAt<'_, E> {}
impl<E> Clone for CursorAt<'_, E> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<P, W> Reads<'_, P, W> {
    pub fn at<E: CursorEntity>(&self, id: EntityRef<E>) -> E::Cursor<'_> {
        E::cursor(CursorAt {
            source: self.inner,
            id,
        })
    }
}

impl<'r, E: WorthEntity> CursorAt<'r, E> {
    pub fn reference(self) -> EntityRef<E> {
        self.id
    }

    pub fn get<T: FieldType, const I: u16>(self, field: FieldRef<E, T, I>) -> Answer<T> {
        let layout = self
            .source
            .snapshot
            .pinned()?
            .core
            .lowered
            .layout(self.id.id().table())
            .map_err(Error::from)?;
        layout.admit_row_type::<E>().map_err(Error::from)?;
        let slot = self.source.call.read(|| {
            self.source.observe_fields(self.id.id(), &[field.index()])?;
            self.source
                .snapshot
                .cursor_slot(self.id.id(), layout.slot(field.index())?)
        })?;
        match slot.ok_or(ReadStop::Missing(self.id.id()))? {
            Some(worth_authz::DisclosedField::Value(value)) => {
                T::read_slot(Some(&value), field.name())
                    .map_err(Error::from)
                    .map_err(Into::into)
            }
            None => T::read_slot(None, field.name())
                .map_err(Error::from)
                .map_err(Into::into),
            Some(
                worth_authz::DisclosedField::Withheld
                | worth_authz::DisclosedField::Redacted(_)
                | worth_authz::DisclosedField::Revealable(_),
            ) => Err(ReadStop::Withheld(field.name())),
        }
    }

    pub fn follow<T: CursorEntity, const I: u16>(
        self,
        field: FieldRef<E, EntityRef<T>, I>,
    ) -> Answer<T::Cursor<'r>> {
        Ok(T::cursor(CursorAt {
            source: self.source,
            id: self.get(field)?,
        }))
    }

    pub fn children<R: WorthRelation<To = E>>(self) -> ChildrenOf<'r, R> {
        ChildrenOf { parent: self }
    }
}

pub struct ChildrenOf<'r, R: WorthRelation> {
    parent: CursorAt<'r, R::To>,
}
pub struct OrderedChildren<'r, R: WorthRelation, T, const I: u16> {
    children: ChildrenOf<'r, R>,
    field: FieldRef<R::From, T, I>,
}
impl<'r, R: WorthRelation> ChildrenOf<'r, R> {
    pub fn order_by<T: FieldType + Ord, const I: u16>(
        self,
        field: FieldRef<R::From, T, I>,
    ) -> OrderedChildren<'r, R, T, I> {
        OrderedChildren {
            children: self,
            field,
        }
    }

    pub fn select<M: RowSelection<Of = R::From>>(self) -> Answer<Vec<M>> {
        let pin = self.parent.source.snapshot.pinned()?;
        if !pin.core.program.parts().relations.contains(&R::RELATION) {
            return Err(Error::undeclared(R::RELATION.name()).into());
        }
        let batch = self.parent.source.batch::<R, _, M>(
            &[self.parent.id],
            EdgeDirection::In,
            usize::MAX,
        )?;
        Ok(batch.into_values())
    }
}
impl<R: WorthRelation, T: Ord + FieldType, const I: u16> OrderedChildren<'_, R, T, I> {
    pub fn select<M: RowSelection<Of = R::From> + SelectedField<T, I>>(self) -> Answer<Vec<M>> {
        let mut rows = self.children.select::<M>()?;
        rows.sort_by(|a, b| a.selected(self.field).cmp(b.selected(self.field)));
        Ok(rows)
    }
}
