//! A producer runs on a private answer view of the caller's pin. Direct
//! footprints select candidates. Discovered dependencies travel with the
//! output through every cache tier, including coalesced computations.
mod dependencies;
mod dynamic;
mod failure;
mod footprint;
mod keys;
mod persisted;
mod predicates;
mod stats;

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::sync::Arc;

use worth_home::ReleaseFence;
use worth_id::CommitId;
use worth_query_decl::{
    decode_atomic, encode_atomic, Declares, Entity, EntityRef, Evaluation, Producer, ProducerDecl,
    WorthEntity, WorthProducer,
};
use worth_relational::ReadView;

pub use failure::Failure as ProduceError;
pub use footprint::{Confined, Reading};
pub use persisted::MemoWriter;

use super::PinnedSnapshot;
use crate::disclose::Pinned;
use crate::home::DisclosureFingerprint;
use crate::memo::{Cached, Dependency, FlightKey, Lookup, MemoStore, Versions};
use crate::Error;

const DIFF_LIMIT: usize = 4096;
const MAX_DEPTH: usize = 16;

fn fresh_producer<W: WorthProducer>() -> Result<ProducerDecl, Error> {
    let decl = W::PRODUCER;
    if decl.evaluation() != Evaluation::Fresh {
        return Err(Error::unsupported(
            decl.name(),
            "only a fresh producer reaches the tier-two memo",
        ));
    }
    Ok(decl)
}

#[derive(Default)]
struct Call {
    persist: bool,
    // Only this callback decides how its own read errors are handled.
    typed: bool,
    // A typed ancestor can still refuse. Reuse validated children, but
    // leave no independent entries behind, including resident promotions.
    read_only: bool,
    refusal: RefCell<Option<Error>>,
    stack: Vec<[u8; 32]>,
    evidence: RefCell<Evidence>,
    suspended: std::cell::Cell<bool>,
}

#[derive(Default)]
struct Evidence {
    dependencies: BTreeSet<Dependency>,
    views: Vec<Arc<ReadView>>,
    cached: Vec<Arc<ReadView>>,
    incomplete: bool,
}

impl Call {
    fn enter(
        &mut self,
        pinned: &Pinned,
        decl: ProducerDecl,
        reading: &Reading<'_>,
    ) -> Result<(), Error> {
        let base = Versions::fresh(CommitId::from_bytes([0; 32]));
        let identity =
            keys::footprint(pinned, decl, reading, &base, keys::inputs(decl, reading))?.finish();
        if self.stack.contains(&identity) {
            return Err(Error::CyclicProducerDependency);
        }
        if self.stack.len() >= MAX_DEPTH {
            return Err(Error::Exec(worth_exec::Error::WorkCeilingReached {
                ceiling: MAX_DEPTH.try_into().unwrap_or(u64::MAX),
            }));
        }
        self.stack.push(identity);
        Ok(())
    }
}

impl Evidence {
    fn merge(&mut self, decl: ProducerDecl, reading: Reading<'_>, evidence: Self) {
        self.incomplete |= decl.requires_fresh_occurrence()
            || evidence.incomplete
            || (evidence.views.is_empty() && evidence.cached.is_empty());
        self.cached.extend(evidence.cached);
        self.views.extend(evidence.views);
        self.dependencies.insert(Dependency::Reading {
            producer: decl.name(),
            relation: reading.relation,
            rows: reading.rows.map(<[_]>::to_vec),
        });
        self.dependencies.extend(evidence.dependencies);
    }

    fn hit(&mut self, cached: &Cached, disclosure: &MemoDisclosure) {
        self.dependencies.clone_from(&cached.dependencies);
        // Only single-posture answers can be published. All their views
        // reduce to one exact fence at this pin, including after reopen.
        self.cached.push(disclosure.view.clone());
    }

    fn release(&self, pinned: &Pinned) -> Result<(), Error> {
        let observed: Vec<_> = self.views.iter().map(Arc::as_ref).collect();
        let cached: Vec<_> = self.cached.iter().map(Arc::as_ref).collect();
        let fence = ReleaseFence::Memo {
            observed: &observed,
            cached: &cached,
        };
        pinned.core.release_after(fence, None, || Ok(()))
    }
}

impl<P> Confined<'_, P> {
    /// Demand a child on this same pin. A persisted computation also
    /// persists its children. Every read contributes to the parent's
    /// validity, including reads behind a refusal the parent handles.
    pub fn produce<Pr, F, T>(&self, reading: Reading<'_>, produce: F) -> Result<T, Error>
    where
        Pr: WorthProducer<Output = T>,
        P: Declares<Producer, Pr>,
        F: FnOnce(&Confined<'_, P>) -> Result<T, Error>,
    {
        self.call
            .read(|| self.child::<Pr, _>(reading, false, produce))
    }

    fn child<W: WorthProducer, F: From<Error>>(
        &self,
        reading: Reading<'_>,
        typed: bool,
        produce: impl FnOnce(&Confined<'_, P>) -> Result<W::Output, F>,
    ) -> Result<W::Output, F>
    where
        P: Declares<Producer, W>,
    {
        if self.call.suspended.replace(true) {
            return Err(Error::CyclicProducerDependency.into());
        }
        let mut child = Call {
            typed,
            read_only: self.call.read_only || self.call.typed,
            persist: self.call.persist,
            stack: self.call.stack.clone(),
            ..Call::default()
        };
        // An outer Confined cannot supply untracked inputs to its child.
        // Merge even a refused demand before the parent handles it.
        let answer = self.root.produce_memo::<W, _>(reading, produce, &mut child);
        self.call.suspended.set(false);
        self.call
            .evidence
            .borrow_mut()
            .merge(W::PRODUCER, reading, child.evidence.into_inner());
        answer
    }

    /// The settled output on an admitted subject, tracked independently
    /// of any declared authored fields.
    pub fn produced<Pr: WorthProducer, E: WorthEntity>(
        &self,
        subject: EntityRef<E>,
    ) -> Result<Option<Pr::Output>, Error>
    where
        P: Declares<Producer, Pr> + Declares<Entity, E>,
    {
        self.call.read(|| {
            self.admit_row(E::ROW_NAME, Some(subject.id()))?;
            let (table, _) = self.snapshot.pinned().core.lowered.produced(Pr::NAME)?;
            if table == subject.id().table() {
                self.call
                    .evidence
                    .borrow_mut()
                    .dependencies
                    .insert(Dependency::Output(Pr::NAME, subject.id()));
            }
            self.snapshot.produced::<Pr, E>(subject)
        })
    }
}

impl<P> PinnedSnapshot<P> {
    /// Answer a declared producer on this snapshot. Equivalent callers
    /// share released results. Use [`Confined::produce`] for nested demands.
    pub fn produce<W: WorthProducer>(
        &self,
        reading: Reading<'_>,
        produce: impl FnOnce(&Confined<'_, P>) -> Result<W::Output, Error>,
    ) -> Result<W::Output, Error>
    where
        P: Declares<Producer, W>,
    {
        self.pinned();
        self.produce_memo::<W, _>(reading, produce, &mut Call::default())
    }

    fn produce_memo<W: WorthProducer, F: From<Error>>(
        &self,
        reading: Reading<'_>,
        produce: impl FnOnce(&Confined<'_, P>) -> Result<W::Output, F>,
        call: &mut Call,
    ) -> Result<W::Output, F>
    where
        P: Declares<Producer, W>,
    {
        let decl = fresh_producer::<W>()?;
        let pinned = &self.pinned;
        call.enter(pinned, decl, &reading)?;
        // Nested demands come back through this same root. An unpublished
        // view must never consult a slot, advance versions or join a flight.
        if pinned.is_attempt() {
            let disclosure = MemoDisclosure::capture(pinned)?;
            return self
                .compute::<W, _>(&disclosure, reading, produce, call)
                .map(|(_, output)| output);
        }
        let slot = call
            .persist
            .then(|| persisted::Slot::open(pinned, decl, &reading))
            .transpose()?;
        if let Some(slot) = &slot
            && let Some(cached) = slot.lookup(pinned, decl, &reading)?
        {
            let answer = decode_atomic(&cached.value);
            if slot.disclosure.current(pinned)? {
                call.evidence.get_mut().hit(&cached, &slot.disclosure);
                stats::record(pinned, decl, &slot.disclosure, &reading, Some(cached.from))?;
                return answer.map_err(Error::from).map_err(F::from);
            }
        }
        let memo = &pinned.core.memo;
        let mut refreshed = false;
        let (disclosure, publication) = loop {
            let (key, disclosure) = keys::memo_key(pinned, decl, &reading)?;
            let lookup = (!decl.requires_fresh_occurrence())
                .then(|| MemoStore::acquire(memo, FlightKey::Produce(key)))
                .transpose()?;
            if disclosure.current(pinned)? {
                let cached = match lookup {
                    Some(Lookup::Resident(value) | Lookup::Shared(value)) => value,
                    Some(Lookup::Retry) => continue,
                    Some(Lookup::Lead(leader)) => break (disclosure, Some((key, Some(leader)))),
                    None => break (disclosure, Some((key, None))),
                };
                if !dependencies::valid(pinned, &disclosure, &cached, None)? {
                    memo.lock().map_err(Error::from)?.discard(&key, &cached);
                    continue;
                }
                let answer = decode_atomic(&cached.value);
                if disclosure.current(pinned)? {
                    if !call.read_only
                        && let (Some(slot), Ok(_)) = (&slot, &answer)
                    {
                        slot.save(pinned, decl, &reading, &disclosure, &cached)?;
                        if !disclosure.current(pinned)? {
                            continue;
                        }
                    }
                    call.evidence.get_mut().hit(&cached, &disclosure);
                    memo.lock().map_err(Error::from)?.validated_hit();
                    stats::record(pinned, decl, &disclosure, &reading, Some(cached.from))?;
                    return answer.map_err(Error::from).map_err(F::from);
                }
            }
            if refreshed {
                break (MemoDisclosure::capture(pinned)?, None);
            }
            refreshed = true;
        };
        stats::record(pinned, decl, &disclosure, &reading, None)?;
        let (value, output) = self.compute::<W, _>(&disclosure, reading, produce, call)?;
        let evidence = call.evidence.get_mut();
        if let Some((key, leader)) = publication
            && !call.read_only
            && !evidence.incomplete
        {
            let cached = Arc::new(Cached {
                from: pinned.commit(),
                value,
                dependencies: evidence.dependencies.clone(),
            });
            match leader {
                Some(leader) => leader.publish(cached.clone()),
                None => memo
                    .lock()
                    .map_err(Error::from)?
                    .record(key, cached.clone()),
            }
            if let Some(slot) = slot {
                if let Err(error) = slot.save(pinned, decl, &reading, &disclosure, &cached) {
                    evidence.incomplete = true;
                    return Err(error.into());
                }
                evidence.release(pinned)?;
            }
        }
        Ok(output)
    }

    fn compute<W: WorthProducer, F: From<Error>>(
        &self,
        disclosure: &MemoDisclosure,
        reading: Reading<'_>,
        produce: impl FnOnce(&Confined<'_, P>) -> Result<W::Output, F>,
        call: &mut Call,
    ) -> Result<(worth_value::Value, W::Output), F> {
        let decl = W::PRODUCER;
        let pinned = &self.pinned;
        let snapshot = Self {
            pinned: Arc::new(pinned.for_producer(disclosure.posture, &disclosure.view)),
            program: self.program,
        };
        #[cfg(debug_assertions)]
        let scope = pinned.core.lowered.settlement.enter();
        let produced = produce(&Confined {
            root: self,
            call,
            snapshot: &snapshot,
            reading: decl.name(),
            queries: reading.queries,
            dynamic: reading.dynamic,
            reads: decl.read_set(),
            rows: reading.rows,
            relation: reading.relation,
            fields: decl.memo_footprint().map(|f| f.fields()),
        })
        .and_then(|output| Ok((encode_atomic(&output).map_err(Error::from)?, output)));
        #[cfg(debug_assertions)]
        drop(scope);
        let produced = match call.refusal.take() {
            Some(error) => Err(error.into()),
            None => produced,
        };
        if pinned.is_attempt() {
            // The preview releases the shared observation at callback exit.
            return produced;
        }
        let evidence = call.evidence.get_mut();
        let own = snapshot.pinned().answer_views()?;
        // A still-suspended call unwound inside a caught child panic.
        evidence.incomplete |= call.suspended.get() || own.len() != 1;
        evidence.views.extend(own);
        evidence.release(pinned)?;
        // A transient posture may still release a freshly computed answer
        // but must never be collapsed into a single cached authority.
        evidence.incomplete |= !disclosure.current(pinned)?;
        produced
    }
}

struct MemoDisclosure {
    posture: DisclosureFingerprint,
    view: Arc<ReadView>,
}

impl MemoDisclosure {
    fn capture(pinned: &Pinned) -> Result<Self, Error> {
        let (posture, view) = pinned.disclosed()?;
        Ok(Self { posture, view })
    }

    fn same_view(&self, other: &Self) -> bool {
        self.posture == other.posture && Arc::ptr_eq(&self.view, &other.view)
    }

    fn current(&self, pinned: &Pinned) -> Result<bool, Error> {
        let fence = ReleaseFence::Memo {
            observed: &[],
            cached: &[&self.view],
        };
        match pinned.core.release_after(fence, None, || Ok(())) {
            Ok(()) => Ok(self.same_view(&Self::capture(pinned)?)),
            Err(Error::ReleaseUnavailable) => Ok(false),
            Err(failed) => Err(failed),
        }
    }
}
