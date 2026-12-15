//! Interval and multikey probes. Each narrows to its index's candidates
//! only when every field the index reads is open, then re-checks the probe
//! against the disclosed values of each visible candidate; otherwise it
//! checks every disclosed row of the aspect. A withheld value never
//! decides a match, so both paths answer the same (S8).

use std::collections::BTreeSet;

use worth_id::{EntityId, SchemaAspectId};
use worth_store::BlobStore;
use worth_value::Value;

use super::query::{disclosed, entity_ids};
use super::{DisclosedFields, ReadView};
use crate::indexes::{IndexSet, KeyProbe, Wanted};
use crate::schema::{Blobs, IndexDecl};
use crate::Error;

impl ReadView {
    /// Nearest visible key, including every visible entity tied there.
    pub fn neighbor_fields(
        &self,
        aspect: SchemaAspectId,
        query: &crate::IndexQuery,
        aspects: &[SchemaAspectId],
    ) -> Result<Vec<DisclosedFields>, Error> {
        let shape = self.shape(aspect)?;
        self.disclose(|disclosure| {
            let (ids, _) = self
                .indexes()
                .nearest(&self.schema, aspect, None, query, |entity| {
                    let row = self.projected((entity, aspect), &shape, disclosure)?;
                    Ok(matches!(row, super::lookup::DisclosedLookup::Visible(row) if row.observed()))
                })?;
            self.fields_in(disclosure, &ids, None, aspects, None)
        })
    }

    /// Visible entities whose disclosed interval of `aspect` contains
    /// `point`, in entity order.
    pub fn stab(&self, aspect: SchemaAspectId, point: &Value) -> Result<Vec<EntityId>, Error> {
        self.stab_fields(aspect, point, &[]).map(entity_ids)
    }

    /// Requested fields of rows whose disclosed interval contains the point.
    pub fn stab_fields(
        &self,
        aspect: SchemaAspectId,
        point: &Value,
        aspects: &[SchemaAspectId],
    ) -> Result<Vec<DisclosedFields>, Error> {
        let Some((low, high)) = self.schema.indexes().iter().find_map(|decl| {
            if let IndexDecl::Interval {
                aspect: a,
                low,
                high,
            } = *decl
                && a == aspect
            {
                Some((low, high))
            } else {
                None
            }
        }) else {
            return Ok(Vec::new());
        };
        let candidates = || self.indexes().stab(&self.schema, aspect, point);
        let Some(point) = Value::ordered_key(point) else {
            return Ok(Vec::new());
        };
        let first = low.min(high);
        let fields = first..low.max(high) + 1;
        self.probe(aspect, fields, aspects, candidates, |values| {
            // The probe passes exactly the fields `first..` onward; a bound
            // outside them reads as absent and matches nothing.
            let bound = |at: usize| {
                values
                    .get(at - first)
                    .copied()
                    .flatten()
                    .and_then(Value::ordered_key)
            };
            Ok(match (bound(low), bound(high)) {
                (Some(lower), Some(upper)) => {
                    (lower.first() == upper.first() && lower <= point && point <= upper)
                        .then_some(())
                }
                _ => None,
            })
        })
    }

    /// Visible entities of `aspect` posted under `key`, in entity order.
    pub fn probe_exact(&self, aspect: SchemaAspectId, key: &Value) -> Result<Vec<EntityId>, Error> {
        self.probe_fields(aspect, KeyProbe::Exact(key), &[], None)
            .map(entity_ids)
    }

    /// Visible entities of `aspect` posted under every one of `keys`,
    /// intersecting from the shortest posting list.
    pub fn probe_and(
        &self,
        aspect: SchemaAspectId,
        keys: &[Value],
    ) -> Result<Vec<EntityId>, Error> {
        self.probe_fields(aspect, KeyProbe::All(keys), &[], None)
            .map(entity_ids)
    }

    /// Visible entities of `aspect` posted under any of `keys`.
    pub fn probe_or(&self, aspect: SchemaAspectId, keys: &[Value]) -> Result<Vec<EntityId>, Error> {
        self.probe_fields(aspect, KeyProbe::Any(keys), &[], None)
            .map(entity_ids)
    }

    /// Visible entities of `aspect` posted under a key in `low..=high`;
    /// none when `low` orders after `high`.
    pub fn probe_range(
        &self,
        aspect: SchemaAspectId,
        low: &Value,
        high: &Value,
    ) -> Result<Vec<EntityId>, Error> {
        self.probe_fields(aspect, KeyProbe::Range(low, high), &[], None)
            .map(entity_ids)
    }

    fn indexes(&self) -> &IndexSet {
        &self.selected.snapshot.indexes
    }

    /// Requested fields of rows satisfying the disclosed key predicate. An
    /// extractor rechecking a row reads its blobs from `overlay` when that
    /// holds them, as a previewed commit's in-memory blobs do.
    pub fn probe_fields(
        &self,
        aspect: SchemaAspectId,
        probe: KeyProbe<'_>,
        aspects: &[SchemaAspectId],
        overlay: Option<&BlobStore>,
    ) -> Result<Vec<DisclosedFields>, Error> {
        if let KeyProbe::Range(low, high) = probe {
            match (Value::ordered_key(low), Value::ordered_key(high)) {
                (Some(low), Some(high)) if low <= high => {}
                _ => return Ok(Vec::new()),
            }
        }
        let decl = IndexDecl::Multikey { aspect };
        if !self.schema.indexes().contains(&decl) {
            return Ok(Vec::new());
        }
        let wanted = Wanted::of(probe);
        let width = self.schema.aspect(aspect)?.width();
        let candidates = || self.indexes().keys(&self.schema, aspect, probe);
        let pages = self.indexes().pages();
        let blobs = Blobs::stored(pages).overlaid(overlay);
        let extracted = self.schema.extractor(aspect).is_some();
        self.probe(aspect, 0..width, aspects, candidates, |values| {
            // An extractor reads the whole row, so it runs only on a row
            // disclosed whole; stored keys are each field's own value, so a
            // withheld field simply contributes none.
            let keys = match extracted {
                true => match disclosed(values) {
                    Some(fields) => IndexSet::row_keys(&self.schema, &decl, &fields, blobs)?,
                    None => return Ok(None),
                },
                false => values
                    .iter()
                    .flatten()
                    .map(|&value| value.clone())
                    .collect(),
            };
            let keys: BTreeSet<Vec<u8>> = keys.iter().filter_map(Value::ordered_key).collect();
            Ok(wanted.matches(&keys).then_some(()))
        })
    }
}
