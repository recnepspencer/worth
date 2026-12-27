//! Ordered keyed home records and their derived expiry index.
//!
//! Each keyed record lives in [`SystemCluster::Records`] under
//! [`KEYED_RECORD_TABLE`] keyed by
//! `(record_type_tag(space), user_key[..16], key_hash64(space, user_key))`.
//! Its row stores `[Value::Bytes(user_key), expiry, ...fields]` where `expiry`
//! is `Value::Bool(false)` for non-expiring records and
//! `Value::Timestamp(expires_at)` for expiring ones. Expiring records are
//! indexed in [`SystemCluster::RecordExpiries`] by `(ordered_ts, record_key)`
//! inside [`RowSpace::apply`], keeping the expiry index consistent across
//! writes, overwrites, deletions, replay and forks.

use std::ops::RangeInclusive;

use worth_id::{Derivation, Domain, EntityId, SchemaAspectId, TableId};
use worth_value::{InlineBytes, Timestamp, Value};

use super::cell::{cell, StoredCell, AUTHORED};
use super::key::{RowKey, SystemCluster};
use super::space::{RowChange, RowSpace};
use crate::Error;

/// Reserved table id within [`SystemCluster::Records`] distinguishing ordered
/// keyed records from legacy [`SystemTable::HostRecords`] and merge-review rows.
pub const KEYED_RECORD_TABLE: TableId = TableId::new(u32::MAX - 5);

/// Deterministic 64-bit tag for a keyed record space name.
pub fn record_type_tag(space: &str) -> u64 {
    let digest = Derivation::new(Domain::Record)
        .fixed(b"space\0")
        .fixed(space.as_bytes())
        .finish();
    let [a, b, c, d, e, f, g, h, ..] = digest;
    u64::from_le_bytes([a, b, c, d, e, f, g, h])
}

fn pack_key(tag: u64, prefix: [u8; 16], hash: u64) -> RowKey {
    let p0 = u32::from_be_bytes([prefix[0], prefix[1], prefix[2], prefix[3]]);
    let p1 = u32::from_be_bytes([prefix[4], prefix[5], prefix[6], prefix[7]]);
    let p2 = u32::from_be_bytes([prefix[8], prefix[9], prefix[10], prefix[11]]);
    let p3 = u32::from_be_bytes([prefix[12], prefix[13], prefix[14], prefix[15]]);
    let h_hi = u32::try_from(hash >> 32).unwrap_or(0);
    let h_lo = u32::try_from(hash & 0xFFFF_FFFF).unwrap_or(0);
    let slot = (u64::from(p3) << 32) | u64::from(h_hi);
    RowKey::system(
        SystemCluster::Records,
        EntityId::new(KEYED_RECORD_TABLE, tag, p0),
        SchemaAspectId::new(p1),
    )
    .with_item(EntityId::new(TableId::new(p2), slot, h_lo))
}

/// Ordered key of a keyed home record in `space` under `user_key`.
pub fn keyed_record_key(space: &str, user_key: &[u8]) -> RowKey {
    let tag = record_type_tag(space);
    let mut prefix = [0u8; 16];
    let copy = user_key.len().min(16);
    if let (Some(dst), Some(src)) = (prefix.get_mut(..copy), user_key.get(..copy)) {
        dst.copy_from_slice(src);
    }
    let digest = Derivation::new(Domain::Record)
        .fixed(b"key\0")
        .framed(space.as_bytes())
        .framed(user_key)
        .finish();
    let [a, b, c, d, e, f, g, h, ..] = digest;
    let hash = u64::from_be_bytes([a, b, c, d, e, f, g, h]);
    pack_key(tag, prefix, hash)
}

/// Inclusive [`RowKey`] range covering every keyed record in `space` whose
/// `user_key` starts with `prefix`.
pub fn keyed_record_prefix_range(space: &str, prefix: &[u8]) -> RangeInclusive<RowKey> {
    let tag = record_type_tag(space);
    let copy = prefix.len().min(16);
    let mut low = [0u8; 16];
    let mut high = [0xFFu8; 16];
    if let Some(src) = prefix.get(..copy) {
        if let Some(dst) = low.get_mut(..copy) {
            dst.copy_from_slice(src);
        }
        if let Some(dst) = high.get_mut(..copy) {
            dst.copy_from_slice(src);
        }
    }
    pack_key(tag, low, 0)..=pack_key(tag, high, u64::MAX)
}

/// Exact successor of `key` within the same `record_type_tag`, or `None` at
/// the tag's upper bound.
pub fn next_keyed_record_key(key: RowKey) -> Option<RowKey> {
    let mut p0 = key.entity().generation();
    let mut p1 = key.aspect().get();
    let mut p2 = key.item().table().get();
    let mut slot = key.item().slot();
    let mut h_lo = key.item().generation();
    let (v, carry) = h_lo.overflowing_add(1);
    h_lo = v;
    let mut c = carry;
    if c {
        let (v, carry) = slot.overflowing_add(1);
        slot = v;
        c = carry;
    }
    if c {
        let (v, carry) = p2.overflowing_add(1);
        p2 = v;
        c = carry;
    }
    if c {
        let (v, carry) = p1.overflowing_add(1);
        p1 = v;
        c = carry;
    }
    if c {
        let (v, carry) = p0.overflowing_add(1);
        p0 = v;
        if carry {
            return None;
        }
    }
    Some(
        RowKey::system(
            SystemCluster::Records,
            EntityId::new(key.entity().table(), key.entity().slot(), p0),
            SchemaAspectId::new(p1),
        )
        .with_item(EntityId::new(TableId::new(p2), slot, h_lo)),
    )
}

/// Canonical row values for a keyed record: `[user_key, expiry, ...fields]`.
pub fn keyed_row(
    key: &[u8],
    expiry: Option<Timestamp>,
    mut fields: Vec<Value>,
) -> Result<Vec<Value>, Error> {
    let marker = expiry.map_or(Value::Bool(false), Value::Timestamp);
    fields.insert(0, marker);
    fields.insert(0, Value::Bytes(InlineBytes::try_new(key.to_vec())?));
    Ok(fields)
}

/// Decodes `[user_key, expiry, ...fields]` from a stored keyed record row.
pub fn keyed_row_parts(
    row: Option<Vec<Value>>,
) -> Result<Option<(InlineBytes, Option<Timestamp>, Vec<Value>)>, Error> {
    let Some(mut values) = row else {
        return Ok(None);
    };
    if values.len() < 2 {
        return Err(Error::Corrupt("record header"));
    }
    let rest = values.split_off(2);
    let mut head = values.into_iter();
    let Some(Value::Bytes(user_key)) = head.next() else {
        return Err(Error::Corrupt("record key"));
    };
    let expiry = match head.next() {
        Some(Value::Bool(false)) => None,
        Some(Value::Timestamp(at)) => Some(at),
        _ => return Err(Error::Corrupt("record expiry")),
    };
    Ok(Some((user_key, expiry, rest)))
}

/// Fields of keyed record `key` without expiry filtering (for non-expiring
/// host registries and direct checks).
pub fn keyed_fields(row: Option<Vec<Value>>, key: &[u8]) -> Result<Option<Vec<Value>>, Error> {
    let Some((stored_key, _, fields)) = keyed_row_parts(row)? else {
        return Ok(None);
    };
    if stored_key.as_bytes() != key {
        return Err(Error::Corrupt("record key"));
    }
    Ok(Some(fields))
}

/// Fields of keyed record `key` at `now`, treating an expired row as absent.
pub fn keyed_fields_at(
    row: Option<Vec<Value>>,
    key: &[u8],
    now: Timestamp,
) -> Result<Option<Vec<Value>>, Error> {
    let Some((stored_key, expiry, fields)) = keyed_row_parts(row)? else {
        return Ok(None);
    };
    if stored_key.as_bytes() != key {
        return Err(Error::Corrupt("record key"));
    }
    if expiry.is_some_and(|at| at <= now) {
        return Ok(None);
    }
    Ok(Some(fields))
}

/// Order-preserving bijection from signed `Timestamp` micros to `u64`.
fn ordered_timestamp(ts: Timestamp) -> u64 {
    u64::from_be_bytes(ts.unix_micros().to_be_bytes()) ^ (1u64 << 63)
}

/// Inverse of [`ordered_timestamp`].
pub fn expiry_of_key(key: &RowKey) -> Timestamp {
    let raw = key.entity().slot() ^ (1u64 << 63);
    Timestamp::from_unix_micros(i64::from_be_bytes(raw.to_be_bytes()))
}

/// Expiry index key in [`SystemCluster::RecordExpiries`] for `target` expiring
/// at `expires_at`.
pub fn record_expiry_key(expires_at: Timestamp, target: RowKey) -> RowKey {
    let digest = Derivation::new(Domain::Record)
        .fixed(b"expiry\0")
        .u64(target.entity().slot())
        .u64(u64::from(target.entity().generation()))
        .u64(u64::from(target.aspect().get()))
        .u64(u64::from(target.item().table().get()))
        .u64(target.item().slot())
        .u64(u64::from(target.item().generation()))
        .finish();
    let d0 = u32::from_be_bytes([digest[0], digest[1], digest[2], digest[3]]);
    let d1 = u32::from_be_bytes([digest[4], digest[5], digest[6], digest[7]]);
    let d2 = u32::from_be_bytes([digest[8], digest[9], digest[10], digest[11]]);
    let d3 = u64::from_be_bytes([
        digest[12], digest[13], digest[14], digest[15], digest[16], digest[17], digest[18],
        digest[19],
    ]);
    let d4 = u32::from_be_bytes([digest[20], digest[21], digest[22], digest[23]]);
    RowKey::system(
        SystemCluster::RecordExpiries,
        EntityId::new(TableId::new(0), ordered_timestamp(expires_at), d0),
        SchemaAspectId::new(d1),
    )
    .with_item(EntityId::new(TableId::new(d2), d3, d4))
}

/// Inclusive range of every expired record index entry with `expires_at <= until`.
pub fn record_expiry_range(until: Timestamp) -> RangeInclusive<RowKey> {
    let low = RowKey::system(
        SystemCluster::RecordExpiries,
        EntityId::new(TableId::new(0), 0, 0),
        SchemaAspectId::new(0),
    );
    let high = RowKey::system(
        SystemCluster::RecordExpiries,
        EntityId::new(TableId::new(0), ordered_timestamp(until), u32::MAX),
        SchemaAspectId::new(u32::MAX),
    )
    .with_item(EntityId::new(TableId::new(u32::MAX), u64::MAX, u32::MAX));
    low..=high
}

/// Encodes a target `KeyedRecords` [`RowKey`] as the cell of a `RecordExpiries` row.
pub fn encode_expiry_target(target: RowKey) -> StoredCell {
    cell(vec![
        Value::UInt(target.entity().slot()),
        Value::UInt(u64::from(target.entity().generation())),
        Value::UInt(u64::from(target.aspect().get())),
        Value::UInt(u64::from(target.item().table().get())),
        Value::UInt(target.item().slot()),
        Value::UInt(u64::from(target.item().generation())),
    ])
}

/// Decodes a target `KeyedRecords` [`RowKey`] from a `RecordExpiries` cell.
pub fn decode_expiry_target(stored: &StoredCell) -> Result<RowKey, Error> {
    let [Value::UInt(tag), Value::UInt(p0), Value::UInt(p1), Value::UInt(p2), Value::UInt(slot), Value::UInt(h_lo)] =
        stored.fields()?
    else {
        return Err(Error::Corrupt("record expiry target"));
    };
    let u32_of = |v: u64| u32::try_from(v).map_err(|_| Error::Corrupt("record expiry target"));
    Ok(RowKey::system(
        SystemCluster::Records,
        EntityId::new(KEYED_RECORD_TABLE, *tag, u32_of(*p0)?),
        SchemaAspectId::new(u32_of(*p1)?),
    )
    .with_item(EntityId::new(
        TableId::new(u32_of(*p2)?),
        *slot,
        u32_of(*h_lo)?,
    )))
}

/// Extracts the expiry timestamp from column 1 of a `KeyedRecords` cell
/// without reading any spilled blob fields.
pub fn cell_expiry(stored: &StoredCell) -> Result<Option<Timestamp>, Error> {
    match stored.slot(1).and_then(|v| v.into_inline().ok()) {
        Some(Value::Timestamp(at)) => Ok(Some(at)),
        Some(Value::Bool(false)) => Ok(None),
        _ => Err(Error::Corrupt("record expiry")),
    }
}

impl RowSpace {
    /// Maintains [`SystemCluster::RecordExpiries`] from changes to
    /// [`SystemCluster::KeyedRecords`] inside [`RowSpace::apply`].
    pub(super) fn project_record_expiries(
        &self,
        changes: &mut Vec<RowChange>,
    ) -> Result<(), Error> {
        let mut extra = Vec::new();
        for change in changes.iter().filter(|c| {
            c.key.cluster() == SystemCluster::Records.id()
                && c.key.entity().table() == KEYED_RECORD_TABLE
        }) {
            let before = match &change.before {
                Some(atom) => cell_expiry(atom.cell())?,
                None => match self.get(&change.key)? {
                    Some(atom) => cell_expiry(atom.cell())?,
                    None => None,
                },
            };
            let after = change
                .after
                .as_ref()
                .map(cell_expiry)
                .transpose()?
                .flatten();
            if before != after {
                if let Some(old_ts) = before {
                    extra.push(RowChange {
                        key: record_expiry_key(old_ts, change.key),
                        before: None,
                        after: None,
                        phase: AUTHORED,
                    });
                }
                if let Some(new_ts) = after {
                    extra.push(RowChange {
                        key: record_expiry_key(new_ts, change.key),
                        before: None,
                        after: Some(encode_expiry_target(change.key)),
                        phase: AUTHORED,
                    });
                }
            }
        }
        changes.extend(extra);
        Ok(())
    }

    /// Walks up to `limit` live keyed records in `space` whose user key starts
    /// with `prefix`, strictly after `after`, in `worth-ptree` key order.
    /// Returns `(items, next_cursor)`.
    pub fn scan_keyed_records(
        &self,
        space: &str,
        prefix: &[u8],
        after: Option<RowKey>,
        limit: usize,
        now: Option<&dyn Fn() -> Result<Timestamp, Error>>,
    ) -> Result<(Vec<(RowKey, InlineBytes, Vec<Value>)>, Option<RowKey>), Error> {
        if limit == 0 {
            return Ok((Vec::new(), None));
        }
        let base = keyed_record_prefix_range(space, prefix);
        let start = match after {
            Some(prev) => match next_keyed_record_key(prev) {
                Some(next) => next.max(*base.start()),
                None => return Ok((Vec::new(), None)),
            },
            None => *base.start(),
        };
        if start > *base.end() {
            return Ok((Vec::new(), None));
        }
        let mut items = Vec::with_capacity(limit.min(256));
        let mut has_more = false;
        let mut cached_now: Option<Timestamp> = None;
        self.scan_while(&(start..=*base.end()), |key, atom| {
            let fields = atom.cell().materialize(self.pages())?.to_vec();
            let Some((user_key, expiry, payload)) = keyed_row_parts(Some(fields))? else {
                return Ok(true);
            };
            if !user_key.as_bytes().starts_with(prefix) {
                return Ok(true);
            }
            if let (Some(clock), Some(exp)) = (now, expiry) {
                let at = match cached_now {
                    Some(at) => at,
                    None => *cached_now.insert(clock()?),
                };
                if exp <= at {
                    return Ok(true);
                }
            }
            if items.len() == limit {
                has_more = true;
                return Ok(false);
            }
            items.push((*key, user_key, payload));
            Ok(true)
        })?;
        let next = has_more.then(|| items.last().map(|(k, _, _)| *k)).flatten();
        Ok((items, next))
    }
}
