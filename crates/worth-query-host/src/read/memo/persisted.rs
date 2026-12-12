//! Explicit write-through for the home operator. One spine memo row per
//! recipe, audience and footprint stores the full binding, the commit it
//! was computed at and the typed output. The resident clock is disposable:
//! after a restart, advance from that saved commit by the same disclosed
//! diff as a resident reading. If it cannot be checked, recompute.

use std::sync::Arc;

use worth_id::{CommitId, Derivation, EntityId, SchemaAspectId, SystemTable};
use worth_query_decl::{decode_atomic, Declares, Evaluation, ProducerDecl, WorthProducer};
use worth_value::{InlineBytes, Value};

use super::{changed_since, footprint, recipe, Confined, PinnedSnapshot, Reading, Versions};
use crate::disclose::Pinned;
use crate::home::Home;
use crate::lifecycle::FrontDoorOp;
use crate::memo::{FlightKey, Lookup, MemoStore};
use crate::schema::{digest_u32_after_u64, digest_u64};
use crate::Error;

const OUTPUT: SchemaAspectId = SchemaAspectId::new(1);

impl<P> Home<P> {
    /// Produces a reusable reading on this home's snapshot, persisting
    /// misses across reopen. Only the home owner can request a durable
    /// write. Ordinary snapshot reads remain read-only.
    pub fn produce_persisted<W: WorthProducer>(
        &self,
        snapshot: &PinnedSnapshot<P>,
        reading: Reading<'_>,
        produce: impl FnOnce(&Confined<'_, P>) -> Result<W::Output, Error>,
    ) -> Result<W::Output, Error>
    where
        P: Declares<W>,
    {
        self.core.admit(FrontDoorOp::Compute)?;
        let pinned = snapshot.pinned();
        if !Arc::ptr_eq(&self.core, &pinned.core) {
            return Err(Error::unsupported(
                W::PRODUCER.name(),
                "a memo belongs to the snapshot's home",
            ));
        }
        let slot = Slot::open(pinned, W::PRODUCER, &reading)?;
        if let Some(output) = slot.lookup(pinned, W::PRODUCER, &reading)? {
            return Ok(decode_atomic(&output)?);
        }
        snapshot.produce_memo::<W>(reading, produce, Some(&slot))
    }
}

pub(super) struct Slot {
    id: EntityId,
    binding: [u8; 32],
    recipe: Derivation,
    posture: crate::DisclosureFingerprint,
}

impl Slot {
    fn open(pinned: &Pinned, decl: ProducerDecl, reading: &Reading<'_>) -> Result<Self, Error> {
        if decl.evaluation() != Evaluation::Fresh || decl.requires_fresh_occurrence() {
            return Err(Error::unsupported(
                decl.name(),
                "only reusable fresh readings can be persisted",
            ));
        }
        let (posture, view) = pinned.disclosed()?;
        let program = &pinned.core.program;
        let recipe = recipe(decl, reading, posture)
            .framed(program.name().as_bytes())
            .u64(u64::from(program.version()))
            .fixed(&view.relation_epoch().to_bytes());
        // Constant versions identify the footprint independently of the
        // process-local clock. The saved commit supplies the real versions.
        let base = Versions::fresh(CommitId::from_bytes([0; 32]));
        let binding = footprint(pinned, decl, reading, &base, recipe.clone())?.finish();
        let id = EntityId::new(
            SystemTable::HostRecords.table(),
            digest_u64(&binding),
            digest_u32_after_u64(&binding),
        );
        Ok(Self {
            id,
            binding,
            recipe,
            posture,
        })
    }

    fn lookup(
        &self,
        pinned: &Pinned,
        decl: ProducerDecl,
        reading: &Reading<'_>,
    ) -> Result<Option<Value>, Error> {
        let Some(row) = pinned.core.rel.memo(self.id, OUTPUT)? else {
            return Ok(None);
        };
        let Ok([Value::Bytes(binding), Value::Bytes(at), output]) = <[_; 3]>::try_from(row) else {
            return Ok(None);
        };
        if binding.as_bytes() != self.binding {
            return Ok(None);
        }
        let Ok(bytes) = at.as_bytes().try_into() else {
            return Ok(None);
        };
        let from = CommitId::from_bytes(bytes);
        if pinned.commit() != from {
            let view = pinned.view()?;
            let Some(changed) = changed_since(pinned, &view, from)? else {
                return Ok(None);
            };
            let base = Versions::fresh(from);
            let advanced = base.advanced(pinned.commit(), &changed);
            let key = |versions| {
                footprint(pinned, decl, reading, versions, self.recipe.clone())
                    .map(Derivation::finish)
            };
            if key(&base)? != key(&advanced)? {
                return Ok(None);
            }
        }
        Ok((pinned.posture()? == self.posture).then_some(output))
    }

    pub(super) fn save(
        &self,
        pinned: &Pinned,
        decl: ProducerDecl,
        reading: &Reading<'_>,
        posture: crate::DisclosureFingerprint,
        output: &Value,
    ) -> Result<(), Error> {
        if posture != self.posture {
            return Ok(());
        }
        // A plain snapshot may have led the computation. Elect the writer
        // separately, then validate any intervening save at our own commit.
        loop {
            let claim = MemoStore::acquire(&pinned.core.memo, FlightKey::Save(self.binding))?;
            if self.lookup(pinned, decl, reading)?.is_some() || pinned.posture()? != posture {
                return Ok(());
            }
            let Lookup::Lead(_writer) = claim else {
                continue;
            };
            let binding = InlineBytes::try_new(self.binding.to_vec())?;
            let at = InlineBytes::try_new(pinned.commit().to_bytes().to_vec())?;
            let row = vec![Value::Bytes(binding), Value::Bytes(at), output.clone()];
            pinned.core.rel.memo_put(self.id, OUTPUT, Some(row))?;
            return Ok(());
        }
    }
}
