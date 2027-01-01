//! One evaluation owns the manifest and refusal bit. All typed reborrows
//! submit operations to the same dispatch closure.
mod fields;
mod manifest;
use super::{pairs, paths, refusal::Engine, Departing, Evaluation, ProducerStop, Unproduced};
pub(super) use manifest::Manifest;
use manifest::ReadOp as Op;
use std::{cell::Cell, marker::PhantomData, rc::Rc, sync::Arc};
use worth_exec::Work;
use worth_id::EntityId;
use worth_query_decl::lowering::{
    SettledProducer, WorthEntity, WorthIndex, WorthNamingScheme, WorthReadSet, WorthRelation,
};
use worth_query_decl::{self as d, EntityRef};
use worth_relational::{DerivedReads, EntityName, NameSelection, ProducerDefect, ResolvedName};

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
impl<'r, 'g> Source<'_, '_, 'r, 'g> {
    fn reads<T>(&mut self, f: impl FnOnce(&mut DerivedReads<'r, 'g>) -> T) -> T {
        match self {
            Self::Ordinary(r) => f(&mut r.reads.borrow_mut()),
            Self::Pair { reads, .. } | Self::Path { reads, .. } => f(reads),
        }
    }

    /// Stops this evaluation even if the callback catches it. A settled pair
    /// or path names no defect: its inputs cross classes.
    fn refuse(&mut self, defect: ProducerDefect) -> worth_relational::ProducerStop {
        match self {
            Self::Ordinary(r) => r.reads.borrow_mut().defect(defect),
            Self::Pair { reads, .. } | Self::Path { reads, .. } => reads.undisclosed_link(),
        }
    }
}

type Request<'a> = dyn FnMut(&mut Source<'_, '_, '_, '_>) -> Engine<()> + 'a;
type DirectRead<'a> = dyn FnMut(Op, Option<EntityId>, &mut Request<'_>) -> Engine<()> + 'a;

/// The first defect of the prior rows one evaluation reads.
type Failed = Rc<Cell<Option<ProducerDefect>>>;

/// The tracked operations granted to a producer or named helper.
pub struct ProducerReads<'a, C> {
    read: &'a mut DirectRead<'a>,
    work: &'a Work,
    set: PhantomData<fn() -> C>,
    departures: &'a Cell<Option<Failed>>,
}
/// Strict prefix of this ranked evaluation.
pub struct EarlierReads<'a, C>(ProducerReads<'a, C>);

/// Runs one callback to its answer or its own refusal. A stop is neither.
pub(super) fn evaluate<C, T, R>(
    manifest: &Manifest,
    mut source: Source<'_, '_, '_, '_>,
    run: impl FnOnce(&mut ProducerReads<'_, C>) -> Result<T, Unproduced<R>>,
) -> Engine<Result<T, R>> {
    // Ordinary producers also confine owner binding and row emission in output.
    let confinement = match &source {
        Source::Ordinary(_) => None,
        Source::Pair { inputs, .. } => Some(&inputs.settlement),
        Source::Path { inputs, .. } => Some(&inputs.settlement),
    }
    .cloned();
    let mut refused = false;
    // The first stop no answer survives, though the callback caught it.
    let mut stopped = None;
    let departures = Cell::new(None);
    let work = source.reads(|reads| reads.work());
    let mut dispatch = |op: Op, row: Option<EntityId>, request: &mut Request<'_>| {
        let declared = crate::kernel::operation_admitted(
            manifest.contains(op),
            matches!(source, Source::Pair { .. } | Source::Path { .. }),
            matches!(op, Op::Presence(_)),
        );
        let disclosed = match &source {
            Source::Path { visible, .. } => row.is_none_or(|id| visible.contains(&id)),
            Source::Ordinary(r) => row
                .is_none_or(|id| id == r.subject || r.reads.borrow_mut().shares_class(id.table())),
            Source::Pair { .. } => true,
        };
        let strict =
            !op.earlier() || (manifest.contains(Op::Rank) && matches!(source, Source::Ordinary(_)));
        refused = crate::kernel::read_refused(refused, declared, disclosed, op.earlier(), strict);
        let answer = if refused {
            Err(match &mut source {
                // A linked read crosses classes, so its refusal names nothing.
                Source::Ordinary(r) if matches!(op, Op::Linked(..)) => {
                    r.reads.borrow_mut().undisclosed_link()
                }
                Source::Ordinary(_) | Source::Pair { .. } | Source::Path { .. } => {
                    source.refuse(match (declared, disclosed) {
                        (false, _) => ProducerDefect::Undeclared,
                        (true, false) => ProducerDefect::OutsideClass,
                        (true, true) => ProducerDefect::OutOfOrder,
                    })
                }
            })
        } else {
            let running = source.reads(|reads| reads.admit_read());
            let earlier =
                running.and_then(|()| match (&mut source, row.filter(|_| op.earlier())) {
                    (Source::Ordinary(r), Some(id)) => r.reads.borrow_mut().require_earlier(id),
                    (Source::Ordinary(_) | Source::Pair { .. } | Source::Path { .. }, _) => Ok(()),
                });
            earlier.and_then(|()| request(&mut source))
        };
        answer.map_err(|stop| {
            let stop = source.reads(|reads| reads.hold(stop));
            if stop.answerable() {
                return stop;
            }
            *stopped.get_or_insert(stop)
        })
    };
    let callback = || {
        run(&mut ProducerReads {
            read: &mut dispatch,
            work,
            set: PhantomData,
            departures: &departures,
        })
    };
    let result = match confinement {
        Some(scope) => scope
            .confine(|_| (), || Ok(callback()))
            .map_err(|()| source.refuse(ProducerDefect::Undeclared))?,
        None => callback(),
    };
    if let Some(defect) = departures.take().and_then(|failed| failed.get()) {
        let stop = source.reads(|reads| reads.defect(defect));
        stopped.get_or_insert(stop);
    }
    match stopped {
        Some(stop) => Err(stop),
        None => match result {
            Ok(answer) => Ok(Ok(answer)),
            Err(Unproduced::Refused(refusal)) => Ok(Err(refusal)),
            Err(Unproduced::Stopped(ProducerStop(stop))) => Err(stop),
        },
    }
}

/// A prior image can outlive the temporary reader borrow but shares its
/// refusal bit. Only declared columns are materialized by the spine.
pub(super) struct Departure<C> {
    allowed: Arc<[Op]>,
    failed: Failed,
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
    pub(super) fn admit(&self, field: d::lowering::FieldId) -> Result<(), ProducerStop> {
        let refused = crate::kernel::read_refused(
            self.failed.get().is_some(),
            self.allowed.binary_search(&Op::Departing(field)).is_ok(),
            true,
            false,
            false,
        );
        if refused {
            return Err(self.fail(ProducerDefect::Undeclared));
        }
        Ok(())
    }

    /// The evaluation stops for its first defect whatever the callback makes
    /// of the stop.
    pub(super) fn fail(&self, defect: ProducerDefect) -> ProducerStop {
        let first = self.failed.get().unwrap_or(defect);
        self.failed.set(Some(first));
        ProducerStop::defect(first)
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
        C: d::lowering::Includes<S>,
    {
        self.reborrow()
    }
    pub fn earlier(&mut self) -> EarlierReads<'_, C>
    where
        C: d::lowering::Ranked,
    {
        EarlierReads(self.reborrow())
    }
    fn call<T>(
        &mut self,
        op: Op,
        row: Option<EntityId>,
        f: impl FnOnce(&mut Source<'_, '_, '_, '_>) -> Engine<T>,
    ) -> Result<T, ProducerStop> {
        let mut answer = None;
        let mut f = Some(f);
        // The dispatcher admits one request at most once.
        let missed = || ProducerStop::defect(ProducerDefect::Undeclared);
        (self.read)(op, row, &mut |source| {
            if let Some(f) = f.take() {
                answer = Some(f(source)?);
            }
            Ok(())
        })
        .map_err(ProducerStop)?;
        answer.ok_or_else(missed)
    }
    fn ordinary<T>(
        &mut self,
        op: Op,
        row: Option<EntityId>,
        f: impl FnOnce(&mut Evaluation<'_, '_, '_>) -> Engine<T>,
    ) -> Result<T, ProducerStop> {
        self.call(op, row, |source| match source {
            Source::Ordinary(r) => f(r),
            source @ (Source::Pair { .. } | Source::Path { .. }) => {
                Err(source.refuse(ProducerDefect::Undeclared))
            }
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
    /// # use worth_query_decl::lowering::WorthReadSet;
    /// # use worth_query_settle::{ProducerReads, ProducerStop};
    /// # use worth_exec::Work;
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
        let answer = run(&mut self.reborrow(), work).map_err(|ProducerStop(stop)| stop);
        self.lent(|reads| reads.leave_work(answer))
    }

    fn lent<T>(
        &mut self,
        act: impl FnOnce(&mut DerivedReads<'_, '_>) -> Engine<T>,
    ) -> Result<T, ProducerStop> {
        self.call(Op::Work, None, |source| source.reads(act))
    }
    /// Share one closed calculation with other writers of this owner.
    /// Supply all operands, including order, participants and basis. Each
    /// writer still tracks its own reads. The evaluator gets no read handle.
    pub fn shared<Q: d::lowering::WorthShared>(
        &mut self,
        input: &Q,
    ) -> Result<Q::Output, ProducerStop>
    where
        C: SettledProducer + d::lowering::Shares<Q>,
    {
        self.ordinary(Op::Work, None, |r| r.shared(input))
    }

    pub fn rank(&mut self) -> Result<Option<u64>, ProducerStop>
    where
        C: d::lowering::Ranked,
    {
        self.ordinary(Op::Rank, None, |r| r.rank())
    }
}
impl<C> EarlierReads<'_, C> {
    pub fn exists<E: WorthEntity>(&mut self, id: EntityRef<E>) -> Result<bool, ProducerStop>
    where
        C: d::lowering::EarlierPresence<E>,
    {
        self.0
            .ordinary(Op::EarlierPresence(E::ROW_NAME), Some(id.id()), |r| {
                r.exists(id)
            })
    }
    /// This producer's own subjects at strictly earlier ranks, in order.
    pub fn subjects(&mut self) -> Result<Vec<EntityRef<C::Subject>>, ProducerStop>
    where
        C: SettledProducer<Subject: WorthEntity>,
    {
        self.0.ordinary(Op::Rank, None, |r| r.earlier())
    }
    pub fn probe<I: WorthIndex<On: WorthEntity>>(
        &mut self,
        owner: EntityRef<impl WorthEntity>,
        probe: impl Into<I::Probe>,
    ) -> Result<Vec<EntityRef<I::On>>, ProducerStop>
    where
        C: d::lowering::ProbesEarlier<I>,
    {
        let probe = probe.into();
        self.0
            .ordinary(Op::EarlierProbe(I::INDEX.name()), None, |r| {
                let raw = I::lower_probe(probe).map_err(crate::produce::refusal::codec)?;
                r.prefix::<I>(owner, &raw)
            })
    }
    pub fn output<P: SettledProducer>(
        &mut self,
        id: impl d::lowering::SubjectRef<P, d::lowering::Producer, Subject = P::Subject>,
    ) -> Result<Option<P::Output>, ProducerStop>
    where
        C: d::lowering::UsesEarlier<P>,
    {
        self.0
            .ordinary(Op::EarlierOutput(P::PRODUCER.name()), None, |r| {
                r.output::<P>(id, true)
            })
    }
}

mod reads;
