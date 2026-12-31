//! Explicit write-through for the home operator, through its narrow
//! [`MemoWriter`]. One spine memo row per question and audience stores the
//! full binding, the branch and commit it was answered at, the declaration
//! that answered it and the typed answer. After a restart, compare every
//! observation against the saved commit before installing a resident graph
//! node. Recompute when the comparison cannot be made.

mod gesture;
pub(crate) use gesture::capture as capture_gesture;

use std::marker::PhantomData;
use std::sync::{Arc, Weak};

use worth_id::{CommitId, Derivation, Domain, EntityId, SchemaAspectId, SystemTable};
use worth_query_decl::{
    lowering::ProducerDecl, Answer, Declares, Producer, ProgramDecl, WorthRecipe,
};

use super::dependencies::{self, Compared};
use super::engine::Mode;
use super::{asking, MemoDisclosure};
use crate::home::{Core, DisclosureFingerprint, Home, Pinned};
use crate::read::JobContext;
use crate::Error;
use worth_query_runtime::{Cached, FlightKey, Landed, Lookup, MemoStore};
use worth_query_runtime::{StoredDemand as Demand, StoredMemoBinding as MemoBinding};
use worth_query_settle::{digest_u32_after_u64, digest_u64};

const OUTPUT: SchemaAspectId = SchemaAspectId::new(1);

/// The home operator's leave to persist memo readings on one home, and
/// nothing else: it opens no session, ref, branch or governance door. It
/// does not keep the home open; once the home is dropped or closing, every
/// write is refused as closed.
pub struct MemoWriter<P> {
    pub(super) core: Weak<Core>,
    _program: PhantomData<fn(P) -> P>,
}

impl<P> Clone for MemoWriter<P> {
    #[inline]
    fn clone(&self) -> Self {
        Self {
            core: self.core.clone(),
            _program: PhantomData,
        }
    }
}

impl<P> Home<P> {
    /// This home's memo writer, for a producer host that must not hold the
    /// home itself.
    #[inline]
    pub fn memo_writer(&self) -> MemoWriter<P> {
        MemoWriter {
            core: Arc::downgrade(&self.core),
            _program: PhantomData,
        }
    }
}

impl<P> MemoWriter<P> {
    /// Narrow this writer without extending the home's lifetime.
    #[inline]
    pub fn part<M: worth_query_decl::WorthPart>(&self) -> MemoWriter<M>
    where
        P: worth_query_decl::Contains<M>,
    {
        MemoWriter {
            core: self.core.clone(),
            _program: PhantomData,
        }
    }

    /// Asks as [`JobContext::ask`] does and saves the answer, with every
    /// answer it was given, in one batch that outlives this process. Other
    /// jobs answer from what is saved and save nothing themselves.
    /// Refused as closed once the home is dropped or closing, and refused
    /// for a snapshot of another home.
    pub fn persist_answer<W: WorthRecipe>(
        &self,
        job: &JobContext<'_, P>,
        question: &W::Question,
    ) -> Result<Answer<W::Output, W::Refusal>, Error>
    where
        P: Declares<Producer, W>,
    {
        self.admit(job.head.pinned()?, W::PRODUCER)?;
        asking::ask::<W>((job.head, job.work()), question, Mode::Persist)
    }

    /// The home this writer may still write to, which `pinned` must read.
    pub(super) fn admit(&self, pinned: &Pinned, decl: ProducerDecl) -> Result<(), Error> {
        let core = self
            .core
            .upgrade()
            .ok_or_else(|| Error::from(worth_relational::Error::HomeClosed))?;
        core.require_open()?;
        if !Arc::ptr_eq(&core, &pinned.core) {
            return Err(Error::unsupported(
                decl.name(),
                "a memo belongs to the snapshot's home",
            ));
        }
        reusable(decl)
    }
}

pub(super) fn reusable(decl: ProducerDecl) -> Result<(), Error> {
    if decl.requires_fresh_occurrence() {
        return Err(Error::unsupported(
            decl.name(),
            "only reusable fresh answers can be saved",
        ));
    }
    Ok(())
}

#[derive(Clone)]
pub(super) struct Slot {
    pub(super) demand: Demand,
    disclosure: MemoDisclosure,
    adoption: Option<gesture::Destination>,
}

/// The slot of one question for one audience. The epoch its rows were read
/// in is no part of it: the reads themselves tell whether that matters.
pub(super) fn binding(
    program: &ProgramDecl,
    identity: &[u8; 32],
    posture: DisclosureFingerprint,
) -> MemoBinding {
    MemoBinding::new(
        Derivation::new(Domain::Memo)
            .fixed(identity)
            .framed(program.name().as_bytes())
            .u64(program.version().into())
            .fixed(&posture.bytes())
            .finish(),
    )
}

impl Slot {
    pub(super) fn of(demand: Demand, disclosure: MemoDisclosure) -> Self {
        Self {
            demand,
            disclosure,
            adoption: None,
        }
    }

    fn id(&self) -> EntityId {
        let digest = self.demand.binding.as_bytes();
        EntityId::new(
            SystemTable::HostRecords.table(),
            digest_u64(digest),
            digest_u32_after_u64(digest),
        )
    }

    pub(super) fn backed(&self, pinned: &Pinned, cached: &Cached) -> Result<bool, Error> {
        let backing = &pinned.core.memo.lock()?.backing;
        Ok(backing.covers(self.demand.binding, cached, pinned.commit()))
    }

    /// The saved answer whose own reads stand here, with whether answers it
    /// was given are still to be settled.
    pub(super) fn lookup(
        &self,
        pinned: &Pinned,
        decl: ProducerDecl,
    ) -> Result<Option<(Cached, Compared)>, Error> {
        let revision = pinned.core.memo.lock()?.backing.revision;
        let Some(cached) = self.row(pinned, decl, None)? else {
            return Ok(None);
        };
        let compared = self.stands(pinned, &cached)?;
        if compared == Compared::Same && !pinned.is_attempt() {
            let mut memo = pinned.core.memo.lock()?;
            // A concurrent replacement or retirement can invalidate a
            // confirmation between reading the row and checking its inputs.
            if memo.backing.revision == revision {
                memo.backing.confirm(self.demand.binding, &cached, None);
            }
        }
        Ok((compared != Compared::Moved).then_some((cached, compared)))
    }

    /// Read a slot, optionally requiring the frame whose cost was recorded.
    pub(super) fn row(
        &self,
        pinned: &Pinned,
        decl: ProducerDecl,
        offer: Option<&worth_query_runtime::StoredGestureOffer>,
    ) -> Result<Option<Cached>, Error> {
        let program = &pinned.core.program;
        pinned.core.readings.lock()?.durable_lookups += 1;
        worth_query_runtime::stored_decode(
            &pinned.core.rel,
            (self.id(), OUTPUT),
            program,
            self.demand,
            offer,
            (
                worth_query_runtime::stored_generation(
                    program,
                    decl,
                    pinned.core.query_policy().default_page_size,
                ),
                worth_query_runtime::stored_stamp(decl),
            ),
        )
    }

    fn stands(&self, pinned: &Pinned, cached: &Cached) -> Result<Compared, Error> {
        let compared = dependencies::unmoved(pinned, &self.disclosure, cached.from, &cached.reads)?;
        Ok(match self.disclosure.current(pinned)? {
            true => compared,
            false => Compared::Moved,
        })
    }

    /// The commit of the row that makes a save from `pinned` needless: one
    /// equal to what `pinned` reads, or one in its branch's history that
    /// `pinned` is behind, or was undone from.
    fn superseding(
        &self,
        pinned: &Pinned,
        decl: ProducerDecl,
        save: &Cached,
    ) -> Result<Option<CommitId>, Error> {
        let retirement = pinned.core.memo.lock()?.backing.retirement;
        let Some(cached) = self.row(pinned, decl, None)? else {
            return Ok(None);
        };
        let stands = self.stands(pinned, &cached)? == Compared::Same;
        let keep = stands
            || (pinned.core)
                .try_open_view(pinned.branch(), pinned.reader, None)?
                .map(|head| head.view.outranks(cached.from, pinned.commit()))
                .transpose()?
                .unwrap_or(false);
        if keep {
            let mut memo = pinned.core.memo.lock()?;
            if memo.backing.retirement == retirement {
                // Outranking alone settles this pin, never another head.
                memo.backing.confirm(
                    self.demand.binding,
                    save,
                    (!stands).then_some(pinned.commit()),
                );
            }
        }
        Ok(keep.then_some(cached.from))
    }
}

/// The rows a released reading writes, in binding order: two batches that
/// share slots claim them in the same order, so neither waits on the other.
#[derive(Default)]
pub(super) struct Saves(std::collections::BTreeMap<MemoBinding, Save>);

struct Save {
    slot: Slot,
    decl: ProducerDecl,
    cached: Arc<Cached>,
}

impl Saves {
    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(super) fn stage(
        &mut self,
        slot: Slot,
        decl: ProducerDecl,
        disclosure: &MemoDisclosure,
        cached: Arc<Cached>,
    ) {
        if slot.disclosure.same_view(disclosure) {
            let binding = slot.demand.binding;
            self.0.insert(binding, Save { slot, decl, cached });
        }
    }
}

impl Slot {
    /// Writes `saves` as one batch, once no producer callback of the caller
    /// is running. Every claim is held until the batch is written, and a
    /// slot a concurrent writer already filled is left as it is.
    pub(super) fn save(
        pinned: &Pinned,
        mut saves: Saves,
        work: &worth_exec::Work,
    ) -> Result<(), Error> {
        let mut claims = Vec::new();
        let mut writes = Vec::new();
        'slots: while let Some((binding, save)) = saves.0.pop_first() {
            let slot = &save.slot;
            let claim = loop {
                match MemoStore::acquire(
                    &pinned.core.memo,
                    FlightKey::Save(binding),
                    work.cancellation(),
                )? {
                    Lookup::Lead(claim) => break claim,
                    Lookup::Landed(Landed::Saved(at, batch)) if at == pinned.commit() => {
                        // The same atomic write covered these slots too. Do
                        // not fetch their cold payloads to confirm it again.
                        for id in batch.iter() {
                            saves.0.remove(id);
                        }
                        continue 'slots;
                    }
                    Lookup::Landed(_) | Lookup::Retry => {}
                }
            };
            if let Some(at) = slot.superseding(pinned, save.decl, &save.cached)? {
                claim.saved(at, Arc::default());
            } else if slot.disclosure.current(pinned)? {
                let row = worth_query_runtime::stored_encode(
                    (
                        &pinned.core.program,
                        pinned.core.query_policy().default_page_size,
                    ),
                    save.decl,
                    (binding, pinned.branch()),
                    (pinned.commit(), &save.cached),
                    slot.demand
                        .output
                        .map(|out| (slot.disclosure.posture.bytes(), out)),
                )?;
                writes.push((slot.id(), Some(row)));
                claims.push((claim, binding, save));
            } else {
                return Err(Error::release_unavailable());
            }
        }
        if !writes.is_empty() {
            let retirement = pinned.core.memo.lock()?.backing.retirement;
            pinned.core.rel.memo_put_batch(OUTPUT, &writes)?;
            let mut memo = pinned.core.memo.lock()?;
            for (_, binding, save) in &claims {
                memo.backing.written(*binding, &save.cached, retirement);
                if let Some(slots) = memo.gestures.get_mut(&pinned.branch()) {
                    gesture::record_slot(slots, pinned, save);
                }
            }
        }
        let batch: Arc<[_]> = claims.iter().map(|(_, key, _)| *key).collect();
        for (claim, _, _) in claims {
            claim.saved(pinned.commit(), batch.clone());
        }
        Ok(())
    }
}
