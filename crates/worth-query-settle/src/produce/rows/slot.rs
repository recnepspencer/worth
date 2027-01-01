//! A pending address and its optional explicit lineage, local to this emission.
use super::{
    codec, distinct, ApplyName, Cell, EmittedEntity, Endpoint, ProducerDefect, ProducerStop,
    RawBytes, Rc, Target, WorthKey,
};
use std::sync::Arc;

pub(super) enum Donors {
    Birth,
    Apply(ApplyName),
    Invalid,
}

/// One row returned by `RowSet::put`. Clones address the same pending row.
pub struct Slot<E: EmittedEntity> {
    key: <E as EmittedEntity>::Key,
    address: RawBytes,
    batch: Arc<()>,
    lineage: Option<(u32, Rc<Cell<Donors>>)>,
    failed: Rc<Cell<Option<worth_relational::ProducerStop>>>,
}

impl<E: EmittedEntity> Slot<E> {
    pub(super) fn new(
        key: <E as EmittedEntity>::Key,
        address: RawBytes,
        batch: Arc<()>,
        lineage: Option<(u32, Rc<Cell<Donors>>)>,
        failed: Rc<Cell<Option<worth_relational::ProducerStop>>>,
    ) -> Self {
        Self {
            key,
            address,
            batch,
            lineage,
            failed,
        }
    }

    pub(super) fn is_named(&self) -> bool {
        self.lineage.is_some()
    }

    pub fn key(&self) -> &<E as EmittedEntity>::Key {
        &self.key
    }

    pub(super) fn address(self, batch: &Arc<()>) -> Option<RawBytes> {
        Arc::ptr_eq(batch, &self.batch).then_some(self.address)
    }

    /// Derive this side's name from a departing parent and this row's exact typed key.
    pub fn split_from(&self, parent: <E as EmittedEntity>::Key) -> Result<(), ProducerStop> {
        let side = self.key.clone();
        self.assign(|scheme| {
            let parent = parent.encode_key().map_err(codec)?;
            Ok(Box::new(move |reads, key| {
                reads.emit_split(E::ENTITY.table(), key, parent, (scheme, 1), &side)
            }))
        })
    }

    /// Join at least two distinct departing keys into this row.
    pub fn merged_from<K: std::borrow::Borrow<<E as EmittedEntity>::Key>>(
        &self,
        parents: impl IntoIterator<Item = K>,
    ) -> Result<(), ProducerStop> {
        self.assign(|_| {
            let keys = distinct(parents.into_iter().map(|p| p.borrow().encode_key()), 2)?;
            Ok(Box::new(move |reads, key| {
                reads.emit_merge(E::ENTITY.table(), key, keys)
            }))
        })
    }

    fn assign(
        &self,
        build: impl FnOnce(u32) -> super::Engine<ApplyName>,
    ) -> Result<(), ProducerStop> {
        let invalid = ProducerStop::defect(ProducerDefect::InvalidEmission);
        let Some((scheme, donors)) = &self.lineage else {
            if self.failed.get().is_none() {
                self.failed.set(Some(invalid.0));
            }
            return Err(invalid);
        };
        // Poison first. Catching an invalid or repeated declaration must never
        // turn it back into an implicit birth.
        if !matches!(donors.replace(Donors::Invalid), Donors::Birth) {
            return Err(invalid);
        }
        donors.set(Donors::Apply(build(*scheme).map_err(ProducerStop)?));
        Ok(())
    }
}

impl<E: EmittedEntity> Clone for Slot<E> {
    fn clone(&self) -> Self {
        Self::new(
            self.key.clone(),
            self.address.clone(),
            self.batch.clone(),
            self.lineage.clone(),
            self.failed.clone(),
        )
    }
}
impl<E: EmittedEntity> From<Slot<E>> for Endpoint<E> {
    fn from(slot: Slot<E>) -> Self {
        Self::__local(Target::__new(slot.address, slot.batch))
    }
}
