//! Each admitted row contributes its disclosed integer to one bucket.
//! Missing or withheld keys and values contribute nothing.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use worth_authz::DisclosedField;
use worth_exec::{ChargedBytes, Work};
use worth_id::EntityId;
use worth_value::{encode_column, Value};

use super::reduce::{Aggregate, Totals};
use crate::disclose::Slots;
use crate::Error;

/// One bucket of a fold: the disclosed key value its rows share, by its
/// canonical bytes; the one bucket of an ungrouped fold has none.
#[derive(Clone, Debug)]
pub(super) struct Bucket {
    bytes: Arc<[u8]>,
    key: Option<Value>,
}

impl Bucket {
    fn whole() -> Self {
        Self {
            bytes: Arc::from([]),
            key: None,
        }
    }

    fn keyed(key: &Value) -> Result<Self, Error> {
        let mut bytes = vec![1];
        bytes.extend_from_slice(encode_column(key)?.as_bytes());
        Ok(Self {
            bytes: bytes.into(),
            key: Some(key.clone()),
        })
    }

    /// The key value the bucket's rows disclose; `None` for an ungrouped
    /// fold's one bucket.
    pub(super) fn key(&self) -> Option<&Value> {
        self.key.as_ref()
    }
}

impl Ord for Bucket {
    fn cmp(&self, other: &Self) -> Ordering {
        self.bytes.cmp(&other.bytes)
    }
}

impl PartialOrd for Bucket {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for Bucket {
    fn eq(&self, other: &Self) -> bool {
        self.bytes == other.bytes
    }
}

impl Eq for Bucket {}

/// The reduction of one integer field over the rows a live query admits,
/// by bucket.
pub(super) struct Fold {
    key: Option<usize>,
    field: usize,
    buckets: BTreeMap<Bucket, Totals>,
    /// Where each folded row is, with the value it contributes.
    rows: BTreeMap<EntityId, (Bucket, i64)>,
    /// The buckets the last evaluation changed.
    touched: BTreeSet<Bucket>,
    work: u64,
}

impl Fold {
    /// Folds `field` of every row into one bucket.
    pub(super) fn of(field: usize) -> Self {
        Self::by(None, field)
    }

    /// Folds `field` of every row into the bucket of its `key` field.
    pub(super) fn grouped(key: usize, field: usize) -> Self {
        Self::by(Some(key), field)
    }

    fn by(key: Option<usize>, field: usize) -> Self {
        Self {
            key,
            field,
            buckets: BTreeMap::new(),
            rows: BTreeMap::new(),
            touched: BTreeSet::new(),
            work: 0,
        }
    }

    /// The fields the fold reads of each row: its key, if any, and value.
    pub(super) fn fields(&self) -> Vec<usize> {
        self.key.into_iter().chain([self.field]).collect()
    }

    /// One unit per changed contribution.
    pub(super) fn work(&self) -> u64 {
        self.work
    }

    /// How many buckets the last evaluation changed, when grouped.
    pub(super) fn buckets_touched(&self) -> u64 {
        match self.key {
            Some(_) => worth_id::usize_to_u64(self.touched.len()),
            None => 0,
        }
    }

    /// The buckets the last evaluation changed.
    pub(super) fn touched(&self) -> &BTreeSet<Bucket> {
        &self.touched
    }

    /// The fold over every row, ungrouped.
    pub(super) fn answer(&self) -> Aggregate {
        self.aggregate(&Bucket::whole()).unwrap_or_default()
    }

    /// The fold of `bucket`, while it holds a row.
    pub(super) fn aggregate(&self, bucket: &Bucket) -> Option<Aggregate> {
        self.buckets.get(bucket).map(Totals::answer)
    }

    /// Every bucket holding a row, with its fold.
    pub(super) fn groups(&self) -> impl Iterator<Item = (&Bucket, Aggregate)> {
        (self.buckets.iter()).map(|(bucket, totals)| (bucket, totals.answer()))
    }

    /// Starts an evaluation: no bucket is touched yet.
    pub(super) fn begin(&mut self) {
        self.touched.clear();
        self.work = 0;
    }

    /// Row `entity` as now admitted with `slots`, or no longer admitted.
    pub(super) fn set(
        &mut self,
        work: &Work,
        entity: EntityId,
        slots: Option<&Slots>,
    ) -> Result<(), Error> {
        let now = match slots {
            Some(slots) => self.placed(slots)?,
            None => None,
        };
        let was = self.rows.get(&entity);
        if was == now.as_ref() {
            return Ok(());
        }
        work.charge(1, ChargedBytes::ZERO)?;
        self.work += 1;
        if let Some((bucket, value)) = self.rows.remove(&entity) {
            if let Some(totals) = self.buckets.get_mut(&bucket) {
                totals.remove(value);
                if totals.is_empty() {
                    self.buckets.remove(&bucket);
                }
            }
            self.touched.insert(bucket);
        }
        if let Some((bucket, value)) = now {
            self.buckets
                .entry(bucket.clone())
                .or_default()
                .insert(value);
            self.touched.insert(bucket.clone());
            self.rows.insert(entity, (bucket, value));
        }
        Ok(())
    }

    /// The fold of exactly `rows`, rebuilt; every bucket it held before or
    /// holds now is touched.
    pub(super) fn rebuild<'s>(
        &mut self,
        work: &Work,
        rows: impl Iterator<Item = (EntityId, &'s Slots)>,
    ) -> Result<(), Error> {
        let mut fresh = Self::by(self.key, self.field);
        for (entity, slots) in rows {
            fresh.set(work, entity, Some(slots))?;
        }
        fresh.touched.extend(self.buckets.keys().cloned());
        *self = fresh;
        Ok(())
    }

    /// The bucket and value of the row `slots`, when the reader observes
    /// both its key and its folded field.
    fn placed(&self, slots: &Slots) -> Result<Option<(Bucket, i64)>, Error> {
        let Some(Some(DisclosedField::Value(Value::Int(value)))) = slots.get(self.field) else {
            return Ok(None);
        };
        let bucket = match self.key.map(|key| slots.get(key)) {
            None => Bucket::whole(),
            Some(Some(Some(DisclosedField::Value(key)))) => Bucket::keyed(key)?,
            Some(_) => return Ok(None),
        };
        Ok(Some((bucket, *value)))
    }
}
