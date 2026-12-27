//! Explicit write-through for the home operator, through its narrow
//! [`MemoWriter`]. One spine memo row per
//! recipe, audience and footprint stores the full binding, the branch and
//! commit it was computed at, the declaration that wrote it and the typed
//! output. After a restart, compare every observation against the saved
//! commit before installing a resident graph node. Recompute when the
//! comparison cannot be made.

use std::marker::PhantomData;
use std::sync::{Arc, Weak};

use worth_id::{CommitId, EntityId, SchemaAspectId, SystemTable};
use worth_query_decl::{Declares, Evaluation, Producer, ProducerDecl, WorthProducer};

use super::{
    dependencies, Call, Confined, Inherited, MemoDisclosure, PinnedSnapshot, ProduceError, Reading,
};
use crate::disclose::Pinned;
use crate::home::{Core, Home, IsolatedHome};
use crate::memo::stored::{self, MemoBinding};
use crate::memo::{Cached, FlightKey, Landed, Lookup, MemoStore};
use crate::schema::{digest_u32_after_u64, digest_u64};
use crate::Error;

const OUTPUT: SchemaAspectId = SchemaAspectId::new(1);

/// The home operator's leave to persist memo readings on one home, and
/// nothing else: it opens no session, ref, branch or governance door. It
/// does not keep the home open; once the home is dropped or closing, every
/// write is refused as closed.
pub struct MemoWriter<P> {
    core: Weak<Core>,
    _program: PhantomData<fn() -> P>,
}

impl<P> Clone for MemoWriter<P> {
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
    pub fn memo_writer(&self) -> MemoWriter<P> {
        MemoWriter {
            core: Arc::downgrade(&self.core),
            _program: PhantomData,
        }
    }

    /// [`MemoWriter::produce_persisted`] through this home's own writer.
    pub fn produce_persisted<W: WorthProducer>(
        &self,
        snapshot: &PinnedSnapshot<P>,
        reading: Reading<'_>,
        produce: impl FnOnce(&Confined<'_, P>) -> Result<W::Output, Error>,
    ) -> Result<W::Output, Error>
    where
        P: Declares<Producer, W>,
    {
        self.memo_writer()
            .produce_persisted::<W>(snapshot, reading, produce)
    }

    /// [`MemoWriter::try_produce_persisted`] through this home's own writer.
    pub fn try_produce_persisted<W: WorthProducer, E>(
        &self,
        snapshot: &PinnedSnapshot<P>,
        reading: Reading<'_>,
        produce: impl FnOnce(&Confined<'_, P>) -> Result<W::Output, E>,
    ) -> Result<W::Output, ProduceError<E>>
    where
        P: Declares<Producer, W>,
    {
        self.memo_writer()
            .try_produce_persisted::<W, E>(snapshot, reading, produce)
    }
}

impl<P> MemoWriter<P> {
    /// Produces a reusable reading on this home's snapshot, persisting
    /// misses across reopen. Ordinary snapshot reads answer from the same
    /// memos and write none.
    /// Refused as closed once the home is dropped or closing, and refused
    /// for a snapshot of another home.
    pub fn produce_persisted<W: WorthProducer>(
        &self,
        snapshot: &PinnedSnapshot<P>,
        reading: Reading<'_>,
        produce: impl FnOnce(&Confined<'_, P>) -> Result<W::Output, Error>,
    ) -> Result<W::Output, Error>
    where
        P: Declares<Producer, W>,
    {
        self.admit(snapshot, W::PRODUCER)?;
        snapshot.produce_memo::<W, _>(
            reading,
            produce,
            &mut Call {
                inherited: persisting(),
                ..Call::default()
            },
        )
    }

    /// Persist only successful outputs. Host refusals take precedence
    /// over domain errors, as in [`PinnedSnapshot::try_produce`].
    pub fn try_produce_persisted<W: WorthProducer, E>(
        &self,
        snapshot: &PinnedSnapshot<P>,
        reading: Reading<'_>,
        produce: impl FnOnce(&Confined<'_, P>) -> Result<W::Output, E>,
    ) -> Result<W::Output, ProduceError<E>>
    where
        P: Declares<Producer, W>,
    {
        self.admit(snapshot, W::PRODUCER)?;
        snapshot.produce_memo::<W, _>(
            reading,
            |r| produce(r).map_err(ProduceError::Callback),
            &mut Call {
                inherited: persisting(),
                typed: true,
                ..Call::default()
            },
        )
    }

    fn admit(&self, snapshot: &PinnedSnapshot<P>, decl: ProducerDecl) -> Result<(), Error> {
        let core = (self.core.upgrade()).ok_or(worth_relational::Error::HomeClosed)?;
        admit(&core, snapshot.pinned()?, decl)
    }
}

fn persisting() -> Inherited {
    Inherited {
        persist: true,
        ..Inherited::default()
    }
}

fn admit(core: &Arc<Core>, pinned: &Pinned, decl: ProducerDecl) -> Result<(), Error> {
    core.require_open()?;
    if !Arc::ptr_eq(core, &pinned.core) {
        return Err(Error::unsupported(
            decl.name(),
            "a memo belongs to the snapshot's home",
        ));
    }
    reusable(decl)
}

impl<P> IsolatedHome<P> {
    /// Answers a reusable reading from the memo [`Home::produce_persisted`]
    /// committed for it, under the same disclosure, program and dependency
    /// checks. A miss runs `produce` and keeps its output in memory only:
    /// an isolated home never writes. Refused for a snapshot of another
    /// home.
    pub fn produce_persisted<W: WorthProducer>(
        &self,
        snapshot: &PinnedSnapshot<P>,
        reading: Reading<'_>,
        produce: impl FnOnce(&Confined<'_, P>) -> Result<W::Output, Error>,
    ) -> Result<W::Output, Error>
    where
        P: Declares<Producer, W>,
    {
        admit(&self.home.core, snapshot.pinned()?, W::PRODUCER)?;
        snapshot.produce::<W>(reading, produce)
    }
}

fn reusable(decl: ProducerDecl) -> Result<(), Error> {
    if decl.evaluation() != Evaluation::Fresh || decl.requires_fresh_occurrence() {
        return Err(Error::unsupported(
            decl.name(),
            "only reusable fresh readings can be persisted",
        ));
    }
    Ok(())
}

/// `reading`'s committed memo, if it is still valid on the rows of
/// `disclosure`. Reads the slot and writes nothing, so it needs no leave to
/// persist. A candidate that moves its relation epoch has no memo: landing
/// it would start an epoch nothing was computed at.
pub(super) fn recall(
    pinned: &Pinned,
    decl: ProducerDecl,
    reading: &Reading<'_>,
    disclosure: &MemoDisclosure,
) -> Result<Option<Cached>, Error> {
    if !disclosure.view.epoch_certified() {
        return Ok(None);
    }
    Slot::open(pinned, decl, reading, disclosure.clone())?.lookup(pinned, decl)
}

#[derive(Clone)]
pub(super) struct Slot {
    pub(super) output: Option<(EntityId, usize)>,
    id: EntityId,
    pub(super) binding: MemoBinding,
    pub(super) disclosure: MemoDisclosure,
}

impl Slot {
    pub(super) fn open(
        pinned: &Pinned,
        decl: ProducerDecl,
        reading: &Reading<'_>,
        disclosure: MemoDisclosure,
    ) -> Result<Self, Error> {
        reusable(decl)?;
        let binding = super::keys::durable(pinned, decl, reading, &disclosure)?;
        Ok(Self::bound(
            MemoBinding::new(binding),
            reading.output,
            disclosure,
        ))
    }

    pub(super) fn bound(
        binding: MemoBinding,
        output: Option<(EntityId, usize)>,
        disclosure: MemoDisclosure,
    ) -> Self {
        let digest = binding.as_bytes();
        Self {
            id: EntityId::new(
                SystemTable::HostRecords.table(),
                digest_u64(digest),
                digest_u32_after_u64(digest),
            ),
            binding,
            output,
            disclosure,
        }
    }

    pub(super) fn backed(&self, pinned: &Pinned, cached: &Cached) -> Result<bool, Error> {
        Ok(pinned
            .core
            .memo
            .lock()?
            .backing
            .covers(self.binding, cached, pinned.commit()))
    }

    pub(super) fn lookup(
        &self,
        pinned: &Pinned,
        decl: ProducerDecl,
    ) -> Result<Option<Cached>, Error> {
        let revision = pinned.core.memo.lock()?.backing.revision;
        let Some(cached) = self.row(pinned, decl)? else {
            return Ok(None);
        };
        let valid = self.stands(pinned, &cached)?;
        if valid && !pinned.is_attempt() {
            let mut memo = pinned.core.memo.lock()?;
            // A concurrent replacement or retirement can invalidate a
            // confirmation between reading the row and checking its inputs.
            if memo.backing.revision == revision {
                memo.backing.confirm(self.binding, &cached, None);
            }
        }
        Ok(valid.then_some(cached))
    }

    /// The row in this slot, at whatever commit it was computed.
    fn row(&self, pinned: &Pinned, decl: ProducerDecl) -> Result<Option<Cached>, Error> {
        let program = &pinned.core.program;
        pinned.core.readings.lock()?.durable_lookups += 1;
        stored::decode(
            &pinned.core.rel,
            (self.id, OUTPUT),
            program,
            self.binding,
            (stored::generation(program, decl), stored::stamp(decl)),
        )
    }

    fn stands(&self, pinned: &Pinned, cached: &Cached) -> Result<bool, Error> {
        Ok(dependencies::durable(pinned, &self.disclosure, cached)?
            && self.disclosure.current(pinned)?)
    }

    /// The commit of the row that makes a save from `pinned` needless: one
    /// equal to what `pinned` reads, or one in its branch's history that
    /// `pinned` is behind, or was undone from.
    fn superseding(&self, pinned: &Pinned, save: &Save) -> Result<Option<CommitId>, Error> {
        let retirement = pinned.core.memo.lock()?.backing.retirement;
        let Some(cached) = self.row(pinned, save.decl)? else {
            return Ok(None);
        };
        let stands = self.stands(pinned, &cached)?;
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
                    self.binding,
                    &save.cached,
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
    pub(super) fn merge(&mut self, other: Self) {
        self.0.extend(other.0);
    }

    pub(super) fn stage(
        &mut self,
        slot: Slot,
        decl: ProducerDecl,
        disclosure: &MemoDisclosure,
        cached: Arc<Cached>,
    ) {
        if slot.disclosure.same_view(disclosure) {
            self.0.insert(slot.binding, Save { slot, decl, cached });
        }
    }
}

impl Slot {
    /// Writes `saves` as one batch, once no producer callback of the caller
    /// is running. Every claim is held until the batch is written, and a
    /// slot a concurrent writer already filled is left as it is.
    pub(super) fn save(pinned: &Pinned, saves: Saves) -> Result<(), Error> {
        let mut claims = Vec::new();
        let mut writes = Vec::new();
        for (binding, save) in saves.0 {
            let slot = &save.slot;
            let claim = loop {
                match MemoStore::acquire(&pinned.core.memo, FlightKey::Save(binding))? {
                    Lookup::Lead(claim) => break Some(claim),
                    Lookup::Landed(Landed::Saved(at)) if at == pinned.commit() => break None,
                    Lookup::Landed(_) | Lookup::Retry => {}
                }
            };
            let Some(claim) = claim else {
                continue;
            };
            if let Some(at) = slot.superseding(pinned, &save)? {
                claim.saved(at);
            } else if slot.disclosure.current(pinned)? {
                let row = stored::encode(
                    &pinned.core.program,
                    save.decl,
                    (binding, pinned.branch()),
                    (pinned.commit(), &save.cached),
                    slot.output
                        .map(|out| (slot.disclosure.posture.bytes(), out)),
                )?;
                claims.push((claim, binding, save.cached));
                writes.push((slot.id, Some(row)));
            }
        }
        if !writes.is_empty() {
            let retirement = pinned.core.memo.lock()?.backing.retirement;
            pinned.core.rel.memo_put_batch(OUTPUT, &writes)?;
            let mut memo = pinned.core.memo.lock()?;
            for (_, binding, cached) in &claims {
                memo.backing.written(*binding, cached, retirement);
            }
        }
        for (claim, _, _) in claims {
            claim.saved(pinned.commit());
        }
        Ok(())
    }
}
