//! A pending address and its optional explicit lineage, local to this emission.
use super::{
    codec, distinct, ApplyName, Cell, EmittedEntity, Endpoint, NamePlan, ProducerDefect,
    ProducerStop, RawBytes, Rc, Target, WorthKey,
};
use std::sync::Arc;
use worth_query_decl::lowering::EmittedNames;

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

    /// Move the keeper to this new key. Omitted pieces retire independently.
    pub fn kept_from(&self, keeper: <E as EmittedEntity>::Key) -> Result<(), ProducerStop> {
        self.merge_keeping(keeper, &[])
    }

    /// Continue the keeper's name. Only the listed departing keys redirect
    /// to it. The keeper may stay in place when it absorbs another row.
    pub fn merge_keeping(
        &self,
        keeper: <E as EmittedEntity>::Key,
        absorbed: &[<E as EmittedEntity>::Key],
    ) -> Result<(), ProducerStop> {
        self.assign(|_| {
            if absorbed.is_empty() && keeper == self.key {
                return Err(ProducerDefect::InvalidEmission.into());
            }
            Ok(NamePlan::<E>::keeping(keeper, absorbed)?.apply)
        })
    }

    /// Give a root a stable occurrence, unique within its scheme and disclosure
    /// scope. Repeat it from the first birth to restore after omission, even
    /// under a new key. Consumed roots start a new life. To restore a split
    /// child instead, repeat its original key and [`Self::split_from`].
    pub fn renewable_birth(&self, occurrence: &impl WorthKey) -> Result<(), ProducerStop> {
        self.assign(|_| Ok(NamePlan::<E>::renewable_birth::<EmittedNames<E>>(occurrence).apply))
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
