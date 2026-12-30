//! One evaluation owns the manifest and refusal bit. All typed reborrows
//! submit operations to the same dispatch closure.
mod fields;
mod manifest;
use super::{pairs, paths, Departing, Evaluation};
pub(super) use manifest::Manifest;
use manifest::ReadOp as Op;
use std::{cell::Cell, marker::PhantomData, rc::Rc, sync::Arc};
use worth_exec::Work;
use worth_id::EntityId;
use worth_query_decl::{
    self as d, EntityRef, IndexProbe, SettledProducer, WorthEntity, WorthIndex, WorthNamingScheme,
    WorthReadSet, WorthRelation,
};
use worth_relational::{
    DerivedReads, EntityName, NameSelection, ProducerStop, ResolvedName, Unproduced,
};

pub(super) enum Source<'a, 'p, 'r, 'g> {
    Ordinary(&'a mut Evaluation<'p, 'r, 'g>),
    Pair {
        inputs: &'a pairs::Inputs,
        reads: &'a mut DerivedReads<'r, 'g>,
        right: EntityId,
        restricted: bool,
    },
    Path {
        inputs: &'a paths::Inputs,
        reads: &'a mut DerivedReads<'r, 'g>,
        visible: std::collections::BTreeSet<EntityId>,
        references: &'a mut std::collections::BTreeSet<EntityId>,
    },
}
impl<'g> Source<'_, '_, '_, 'g> {
    /// What every kind of evaluation reads through.
    fn tracked<T>(&mut self, act: impl FnOnce(&mut DerivedReads<'_, 'g>) -> T) -> T {
        match self {
            Self::Ordinary(r) => act(&mut r.reads.borrow_mut()),
            Self::Pair { reads, .. } | Self::Path { reads, .. } => act(reads),
        }
    }
    /// Refuses this evaluation even if the callback catches the error. A
    /// settled pair or path names no reason: its inputs cross classes.
    fn refuse(&mut self, reason: &'static str) -> Unproduced {
        match self {
            Self::Ordinary(r) => r.reads.borrow_mut().refuse_standing(reason),
            Self::Pair { reads, .. } | Self::Path { reads, .. } => reads.undisclosed_link(),
        }
    }
}

type Request<'a> = dyn FnMut(&mut Source<'_, '_, '_, '_>) -> Result<(), Unproduced> + 'a;
type DirectRead<'a> =
    dyn FnMut(Op, Option<EntityId>, &mut Request<'_>) -> Result<(), Unproduced> + 'a;

/// The tracked operations granted to a producer or named helper.
pub struct ProducerReads<'a, C> {
    read: &'a mut DirectRead<'a>,
    work: &'a Work,
    set: PhantomData<fn() -> C>,
    departures: &'a Cell<Option<Rc<Cell<bool>>>>,
}
/// Strict prefix of this ranked evaluation.
pub struct EarlierReads<'a, C>(ProducerReads<'a, C>);

const UNDECLARED: &str = "undeclared producer input";
const UNDISCLOSED: &str =
    "producer read a row other than its subject; it reads only rows disclosed with its output";

fn denied() -> Unproduced {
    Unproduced::refused(UNDECLARED)
}

pub(super) fn evaluate<C, T>(
    manifest: &Manifest,
    mut source: Source<'_, '_, '_, '_>,
    run: impl FnOnce(&mut ProducerReads<'_, C>) -> Result<T, Unproduced>,
) -> Result<T, Unproduced> {
    let mut refused = false;
    let departures = Cell::new(None);
    let work = source.tracked(|reads| reads.work());
    let mut dispatch = |op: Op, row: Option<EntityId>, request: &mut Request<'_>| {
        let declared = manifest.contains(op);
        let disclosed = match &source {
            Source::Path { visible, .. } => row.is_none_or(|id| visible.contains(&id)),
            Source::Ordinary(r) => row
                .is_none_or(|id| id == r.subject || r.reads.borrow_mut().shares_class(id.table())),
            Source::Pair { .. } => true,
        };
        let strict =
            !op.earlier() || (manifest.contains(Op::Rank) && matches!(source, Source::Ordinary(_)));
        refused = crate::kernel::read_refused(refused, declared, disclosed, op.earlier(), strict);
        if refused {
            return Err(match &mut source {
                // A linked read crosses classes, so its refusal names nothing.
                Source::Ordinary(r) if matches!(op, Op::Linked(..)) => {
                    r.reads.borrow_mut().undisclosed_link()
                }
                Source::Ordinary(r) if declared && disclosed => r.reads.borrow_mut().out_of_order(),
                source @ (Source::Ordinary(_) | Source::Pair { .. } | Source::Path { .. }) => {
                    source.refuse(if declared { UNDISCLOSED } else { UNDECLARED })
                }
            });
        }
        source.tracked(|reads| reads.admit_read())?;
        if op.earlier()
            && let Some(id) = row
            && let Source::Ordinary(r) = &mut source
        {
            r.reads.borrow_mut().require_earlier(id)?;
        }
        request(&mut source)
    };
    let result = run(&mut ProducerReads {
        read: &mut dispatch,
        work,
        set: PhantomData,
        departures: &departures,
    });
    if refused || departures.take().is_some_and(|l| l.get()) {
        return Err(denied());
    }
    result
}

/// A prior image can outlive the temporary reader borrow but shares its
/// refusal bit. Only declared columns are materialized by the spine.
pub(super) struct Departure<C> {
    allowed: Arc<[Op]>,
    failed: Rc<Cell<bool>>,
    set: PhantomData<fn() -> C>,
}
impl<C> Clone for Departure<C> {
    fn clone(&self) -> Self {
        Self {
            allowed: self.allowed.clone(),
            failed: self.failed.clone(),
            set: PhantomData,
        }
    }
}
impl<C> Departure<C> {
    pub(super) fn admit(&self, field: d::FieldId) -> Result<(), Unproduced> {
        self.failed.set(crate::kernel::read_refused(
            self.failed.get(),
            self.allowed.binary_search(&Op::Departing(field)).is_ok(),
            true,
            false,
            false,
        ));
        if self.failed.get() {
            Err(denied())
        } else {
            Ok(())
        }
    }
}

impl<C> ProducerReads<'_, C> {
    fn reborrow<S>(&mut self) -> ProducerReads<'_, S> {
        ProducerReads {
            read: self.read,
            work: self.work,
            set: PhantomData,
            departures: self.departures,
        }
    }
    /// Restrict a helper to its explicitly included set.
    pub fn scoped<S: WorthReadSet>(&mut self) -> ProducerReads<'_, S>
    where
        C: d::Includes<S>,
    {
        self.reborrow()
    }
    pub fn earlier(&mut self) -> EarlierReads<'_, C>
    where
        C: d::Ranked,
    {
        EarlierReads(self.reborrow())
    }
    fn call<T>(
        &mut self,
        op: Op,
        row: Option<EntityId>,
        f: impl FnOnce(&mut Source<'_, '_, '_, '_>) -> Result<T, Unproduced>,
    ) -> Result<T, Unproduced> {
        let mut answer = None;
        let mut f = Some(f);
        (self.read)(op, row, &mut |source| {
            answer = Some(f.take().ok_or_else(denied)?(source)?);
            Ok(())
        })?;
        answer.ok_or_else(denied)
    }
    fn ordinary<T>(
        &mut self,
        op: Op,
        row: Option<EntityId>,
        f: impl FnOnce(&mut Evaluation<'_, '_, '_>) -> Result<T, Unproduced>,
    ) -> Result<T, Unproduced> {
        self.call(op, row, |source| match source {
            Source::Ordinary(r) => f(r),
            source @ (Source::Pair { .. } | Source::Path { .. }) => Err(source.refuse(UNDECLARED)),
        })
    }
    /// Lends the work of the commit or preview settling this output, for the
    /// arithmetic between reads. `run` reads through what it is handed, and
    /// may charge the work, nest a scope of it or map over its workers.
    ///
    /// The first stop that work or a read met ends the commit, even if `run`
    /// handled it and answered. A scope nested in the work has limits of its
    /// own: handle its stop, since one returned as the commit's refuses the
    /// commit as this producer's defect.
    ///
    /// Neither the work nor the reads outlive the call:
    /// ```compile_fail
    /// # use worth_query_decl::WorthReadSet;
    /// # use worth_query_host::{ProducerReads, ProducerStop, Work};
    /// fn kept<'a, C: WorthReadSet>(reads: &'a mut ProducerReads<'_, C>) -> Result<&'a Work, ProducerStop> {
    ///     reads.with_work(|_, work| Ok(work))
    /// }
    /// ```
    pub fn with_work<T>(
        &mut self,
        run: impl for<'w> FnOnce(&'w mut ProducerReads<'_, C>, &'w Work) -> Result<T, ProducerStop>,
    ) -> Result<T, ProducerStop>
    where
        C: WorthReadSet,
    {
        self.lent(|reads| reads.enter_work())?;
        let work = self.work;
        let answer = run(&mut self.reborrow(), work);
        self.lent(|reads| reads.leave_work(answer))
    }

    fn lent<T>(
        &mut self,
        act: impl FnOnce(&mut DerivedReads<'_, '_>) -> Result<T, ProducerStop>,
    ) -> Result<T, ProducerStop> {
        self.call(Op::Work, None, |source| Ok(source.tracked(act)))?
    }
    pub fn rank(&mut self) -> Result<Option<u64>, Unproduced>
    where
        C: d::Ranked,
    {
        self.ordinary(Op::Rank, None, |r| r.rank())
    }
    pub fn exists<E: WorthEntity>(&mut self, id: EntityRef<E>) -> Result<bool, Unproduced>
    where
        C: d::ReadsPresence<E>,
    {
        self.ordinary(Op::Presence(E::ROW_NAME), Some(id.id()), |r| r.exists(id))
    }
    pub fn output<P: SettledProducer<Subject: WorthEntity>>(
        &mut self,
        id: EntityRef<P::Subject>,
    ) -> Result<Option<P::Output>, Unproduced>
    where
        C: d::Uses<P>,
    {
        self.ordinary(Op::Output(P::NAME), Some(id.id()), |r| r.output::<P, _>(id))
    }
    pub fn outgoing<R: WorthRelation>(
        &mut self,
        id: EntityRef<R::From>,
    ) -> Result<Vec<EntityRef<R::To>>, Unproduced>
    where
        C: d::ReadsOutgoing<R>,
    {
        self.ordinary(Op::Outgoing(R::RELATION.name()), Some(id.id()), |r| {
            r.outgoing::<R>(id)
        })
    }
    pub fn incoming<R: WorthRelation>(
        &mut self,
        id: EntityRef<R::To>,
    ) -> Result<Vec<EntityRef<R::From>>, Unproduced>
    where
        C: d::ReadsIncoming<R>,
    {
        self.ordinary(Op::Incoming(R::RELATION.name()), Some(id.id()), |r| {
            r.incoming::<R>(id)
        })
    }
    pub fn probe<I: WorthIndex<On: WorthEntity>>(
        &mut self,
        owner: EntityRef<impl WorthEntity>,
        probe: &IndexProbe,
    ) -> Result<Vec<EntityRef<I::On>>, Unproduced>
    where
        C: d::Probes<I>,
    {
        self.call(Op::Probe(I::INDEX.name()), None, |s| match s {
            Source::Ordinary(r) => r.probe::<I>(owner, probe),
            Source::Path {
                inputs,
                reads,
                visible,
                ..
            } => inputs.probe::<I>(reads, visible, owner.id(), probe),
            source @ Source::Pair { .. } => Err(source.refuse(UNDECLARED)),
        })
    }
    pub fn probe_first<I: WorthIndex<On: WorthEntity>>(
        &mut self,
        owner: EntityRef<impl WorthEntity>,
        probe: &IndexProbe,
    ) -> Result<Option<EntityRef<I::On>>, Unproduced>
    where
        C: d::Probes<I>,
    {
        self.ordinary(Op::Probe(I::INDEX.name()), None, |r| {
            r.probe_first::<I>(owner, probe)
        })
    }
    pub fn predecessor<R: WorthRelation, I: WorthIndex<On: WorthEntity>>(
        &mut self,
        id: EntityRef<R::To>,
        probe: &IndexProbe,
    ) -> Result<Vec<EntityRef<I::On>>, Unproduced>
    where
        C: d::ReadsPredecessor<R> + d::Probes<I>,
    {
        self.ordinary(Op::Predecessor(R::RELATION.name()), None, |_| Ok(()))?;
        self.ordinary(Op::Probe(I::INDEX.name()), None, |r| {
            r.predecessor::<R, I>(id, probe)
        })
    }
    pub fn predecessor_named<R: WorthRelation, E: WorthEntity>(
        &mut self,
        id: EntityRef<R::To>,
        name: EntityName,
    ) -> Result<Option<EntityRef<E>>, Unproduced>
    where
        C: d::ReadsPredecessor<R> + d::ReadsPresence<E>,
    {
        self.ordinary(Op::Predecessor(R::RELATION.name()), None, |r| {
            r.predecessor_named::<R, E>(id, name)
        })
    }
    pub fn dispute_precedence<R: WorthRelation>(
        &mut self,
        a: EntityRef<R::From>,
        b: EntityRef<R::To>,
    ) -> Result<(), Unproduced>
    where
        C: d::Disputes<R>,
    {
        self.ordinary(Op::Disputes(R::RELATION.name()), Some(a.id()), |r| {
            r.dispute_precedence::<R>(a, b)
        })
    }
    #[must_use = "an incomplete traversal cannot establish absence"]
    pub fn reaches<R: d::WorthReach>(
        &mut self,
        a: EntityRef<R::Over>,
        b: EntityRef<R::Over>,
    ) -> Result<bool, crate::Error>
    where
        C: d::Reaches<R>,
    {
        self.ordinary(Op::Reaches(R::REACH.name()), None, |r| {
            Ok(r.reaches::<R>(a, b))
        })
        .map_err(|_| crate::Error::Undeclared {
            name: R::REACH.name(),
        })?
    }
    pub fn departing<E: d::EmittedEntity>(&mut self) -> Result<Vec<Departing<E, C>>, Unproduced>
    where
        C: d::Departures<E>,
    {
        let failed = self.departures.take().unwrap_or_default();
        self.departures.set(Some(failed.clone()));
        self.ordinary(Op::Departures(E::ROW_NAME), None, |r| {
            r.departing(&Departure {
                allowed: r.inputs.manifest.0.clone(),
                failed,
                set: PhantomData,
            })
        })
    }
    /// The complete membership of this evaluation's own group or component,
    /// ordered by member id.
    pub fn members<G: d::MemberAddress>(
        &mut self,
        group: &G,
    ) -> Result<Vec<EntityRef<G::Row>>, Unproduced>
    where
        C: SettledProducer<Subject: d::WorthSubject<Ref = G>>,
    {
        self.ordinary(Op::Members, None, |r| r.members(group))
    }
    /// One declared fold, whole. The address must name this output's own
    /// disclosure owner.
    pub fn reduced<R: d::WorthReduction>(
        &mut self,
        at: &d::GroupRef<R::Group>,
    ) -> Result<R::Summary, Unproduced>
    where
        C: d::ReadsReduction<R>,
    {
        self.ordinary(Op::Reduced(R::NAME), None, |r| r.reduced::<R>(at))
    }
    pub fn name_of<S: WorthNamingScheme>(
        &mut self,
        id: EntityId,
    ) -> Result<Option<EntityName>, Unproduced>
    where
        C: d::ReadsNames<S>,
    {
        self.ordinary(Op::Names(S::SCHEME.name()), None, |r| r.name_of::<S>(id))
    }
    pub fn resolve_name<S: WorthNamingScheme>(
        &mut self,
        name: EntityName,
        selection: NameSelection<'_>,
    ) -> Result<ResolvedName<EntityId>, Unproduced>
    where
        C: d::ReadsNames<S>,
    {
        self.ordinary(Op::Names(S::SCHEME.name()), None, |r| {
            r.resolve_name::<S>(name, selection)
        })
    }
    pub fn resolve_stored_name<S: WorthNamingScheme>(
        &mut self,
        name: [u8; 32],
        selection: NameSelection<'_>,
    ) -> Result<ResolvedName<EntityId>, Unproduced>
    where
        C: d::ReadsNames<S>,
    {
        self.ordinary(Op::Names(S::SCHEME.name()), None, |r| {
            r.resolve_stored_name::<S>(name, selection)
        })
    }
    pub fn resolve_side<
        S: d::SplitsWith<D, Target: WorthEntity>,
        D: d::WorthNameDiscriminator<Role = S::Role>,
    >(
        &mut self,
        name: EntityName,
        role: S::Role,
        side: &D,
    ) -> Result<ResolvedName<EntityId>, Unproduced>
    where
        C: d::ReadsNames<S>,
    {
        self.ordinary(Op::Names(S::SCHEME.name()), None, |r| {
            r.resolve_side::<S, D>(name, role, side)
        })
    }
}
impl<C> EarlierReads<'_, C> {
    pub fn exists<E: WorthEntity>(&mut self, id: EntityRef<E>) -> Result<bool, Unproduced>
    where
        C: d::EarlierPresence<E>,
    {
        self.0
            .ordinary(Op::EarlierPresence(E::ROW_NAME), Some(id.id()), |r| {
                r.exists(id)
            })
    }
    /// This producer's own subjects at strictly earlier ranks, in order.
    pub fn subjects(&mut self) -> Result<Vec<EntityRef<C::Subject>>, Unproduced>
    where
        C: SettledProducer<Subject: WorthEntity>,
    {
        self.0.ordinary(Op::Rank, None, |r| r.earlier())
    }
    pub fn probe<I: WorthIndex<On: WorthEntity>>(
        &mut self,
        owner: EntityRef<impl WorthEntity>,
        probe: &IndexProbe,
    ) -> Result<Vec<EntityRef<I::On>>, Unproduced>
    where
        C: d::ProbesEarlier<I>,
    {
        self.0
            .ordinary(Op::EarlierProbe(I::INDEX.name()), None, |r| {
                r.prefix::<I>(owner, probe)
            })
    }
    pub fn output<P: SettledProducer<Subject: WorthEntity>>(
        &mut self,
        id: EntityRef<P::Subject>,
    ) -> Result<Option<P::Output>, Unproduced>
    where
        C: d::UsesEarlier<P>,
    {
        self.0
            .ordinary(Op::EarlierOutput(P::NAME), Some(id.id()), |r| {
                r.output::<P, _>(id)
            })
    }
}
