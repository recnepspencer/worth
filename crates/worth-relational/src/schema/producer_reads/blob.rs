//! A producer reading the content of a blob another producer emitted.
//!
//! The field and its content are read together from the emitting
//! producer's settled set, never the field from the rows and the content
//! from the set: within a settlement the set moves before its rows land,
//! and a reader of both could see a field the set no longer holds. So
//! every settlement reads it alike: a commit, a preview whose blobs never
//! reach the store, a merge preview that only names them, and a reopened
//! home. A set holds the content its own evaluation attached; one read
//! back from a page holds only references, and its blobs are read from the
//! store the commit that settled it landed them in.

use std::sync::Arc;

use worth_id::{EntityId, SchemaAspectId};
use worth_value::{BlobRef, InlineBytes, Value};

use super::{DerivedReads, ProducerFailure, Unproduced};
use crate::rows::{aspect_key, ownership, source_record, EmissionSource, OwnershipRow};

impl DerivedReads<'_, '_> {
    /// The content of the blob field `aspect` of the emitted row `entity`
    /// holds, or `None` when the row, the aspect or the field is absent.
    /// It is admitted and disclosed as [`get`](Self::get) reads the field,
    /// and re-evaluates whenever the emitting producer's set changes. A
    /// blob its producer did not attach, such as one it copied, refuses.
    pub fn blob(
        &mut self,
        entity: EntityId,
        aspect: SchemaAspectId,
    ) -> Result<Option<InlineBytes>, Unproduced> {
        self.admit_fields(aspect)?;
        if self.read_placement(entity, None)?.is_none() {
            return Ok(None);
        }
        let unemitted = || Unproduced::refused("a producer reads only blobs producers attach");
        let writer = self.schema.emitter(entity.table()).ok_or_else(unemitted)?;
        let Some(source) = self.tracked(&source_record(entity))? else {
            return Ok(None);
        };
        let corrupt = |_| Unproduced::refused("an emitted row's source does not decode");
        let subject = EmissionSource::decode(&source).map_err(corrupt)?.subject;
        let Some(slot) = self.tracked(&ownership(subject, writer).with_item(entity))? else {
            return Ok(None);
        };
        let local = (
            entity.table().get(),
            OwnershipRow::decode(&slot).map_err(corrupt)?.key,
        );
        let place = self.placement(subject)?.ok_or_else(unemitted)?;
        let key = aspect_key(place, subject, writer);
        let read = self.reads.producer_value(self.source, &key);
        let set = match self.record(read)? {
            Some(Ok((_, set))) => set,
            Some(Err(ProducerFailure::Refused(reason))) => return Err(Unproduced::refused(reason)),
            Some(Err(ProducerFailure::Store(fault))) => {
                return Err(self.unavailable(Arc::clone(fault)));
            }
            None => {
                return Err(match (self.deferred)(key) {
                    Some(fault) => self.unavailable(Arc::new(fault)),
                    None => unemitted(),
                });
            }
        };
        // A row the set no longer holds is leaving with this settlement.
        let cell = set.rows.get(&local).and_then(|row| row.get(&aspect.get()));
        match cell.map(Vec::as_slice) {
            None | Some([]) => Ok(None),
            Some([Value::Blob(blob)]) if set.blobs.contains(blob) => {
                match set.blobs.content(blob) {
                    Some(content) => Ok(Some(content.clone())),
                    None => self.stored(blob).map(Some),
                }
            }
            Some([Value::Blob(_)]) => Err(unemitted()),
            Some(_) => Err(Unproduced::refused(
                "a blob read of a field holding no blob",
            )),
        }
    }

    /// The content an earlier commit landed under `blob`.
    fn stored(&mut self, blob: &BlobRef) -> Result<InlineBytes, Unproduced> {
        match self.pages.blob(blob) {
            Ok(bytes) => InlineBytes::try_new(bytes)
                .map_err(|_| Unproduced::refused("a stored blob exceeds a producer read")),
            Err(crate::Error::Store(fault)) => Err(self.unavailable(Arc::new(fault))),
            Err(_) => Err(Unproduced::refused("an emitted blob could not be read")),
        }
    }
}
