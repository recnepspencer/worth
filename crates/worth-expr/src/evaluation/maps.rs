//! Map construction, lookup, and enumeration.
//!
//! A map literal sorts its entries by a bottom-up merge sort that charges one
//! unit per placed entry plus its key comparisons. Equal keys end adjacent in
//! sorted order and a comparison sort compares every adjacent pair, so a
//! duplicate key always meets its twin and denies. Lookup is a binary search
//! over the canonical order. A map read from an operand records the presence
//! of each key it looked up or enumerated, and hashing a key into its path
//! pays one unit per word of the key.

use std::cmp::Ordering;
use std::sync::Arc;

use crate::error::{Detail, Error, ExpressionResult};
use crate::width::usize_to_u64;

use super::compare::compare;
use super::cost::words;
use super::invariant::Established;
use super::machine::{Held, Runtime};
use super::paths::{ExpressionReadKind, Origin};
use super::value::{Composite, ExpressionValue, Repr};

/// A map literal's canonical value. `items` alternate key and value in
/// source order; its origin keeps each value's, in entry order.
pub(super) fn sort(items: Vec<Held>, runtime: &mut Runtime) -> ExpressionResult<Held> {
    let (mut keys, mut values) = (Vec::new(), Vec::new());
    let mut items = items.into_iter();
    while let (Some(key), Some(value)) = (items.next(), items.next()) {
        keys.push(key.value);
        values.push(value);
    }
    let entries = keys.len();
    // Entry indices sorted in runs of `width`, and the next pass's runs.
    let mut order: Vec<usize> = (0..entries).collect();
    let mut merged = vec![0; entries];
    let mut width = 1;
    while width < entries {
        let mut start = 0;
        while start < entries {
            let middle = (start + width).min(entries);
            let end = (start + 2 * width).min(entries);
            let (mut left, mut right) = (start, middle);
            for placed in start..end {
                runtime.meter.work(1)?;
                let take_left = if left == middle {
                    false
                } else if right == end {
                    true
                } else {
                    let (a, b) = (key(&keys, &order, left)?, key(&keys, &order, right)?);
                    match compare(a, b, &mut runtime.meter)? {
                        Ordering::Equal => {
                            return Err(Error::new(Detail::InvalidValue("map keys are unique")));
                        }
                        Ordering::Less => true,
                        Ordering::Greater => false,
                    }
                };
                let from = if take_left { &mut left } else { &mut right };
                let entry = order.get(*from).copied();
                let entry = entry.established("merge positions index the order")?;
                let slot = merged.get_mut(placed);
                *slot.established("placed entries fit the merged order")? = entry;
                *from += 1;
            }
            start = end;
        }
        std::mem::swap(&mut order, &mut merged);
        width *= 2;
    }
    runtime.meter.allocate(16 + 16 * usize_to_u64(entries))?;
    let (mut items, mut origins) = (Vec::new(), Vec::new());
    for index in &order {
        let (Some(key), Some(value)) = (keys.get(*index), values.get(*index)) else {
            return Err(Error::invariant("the sort order permutes the entries"));
        };
        items.extend([key.clone(), value.value.clone()]);
        origins.extend([Origin::Computed, value.origin.clone()]);
    }
    Ok(Held {
        value: ExpressionValue(Repr::Map(Composite::new(items))),
        origin: runtime.recorder.parts(origins)?,
    })
}

/// The key of the entry at sort position `position`.
fn key(
    keys: &[ExpressionValue],
    order: &[usize],
    position: usize,
) -> ExpressionResult<ExpressionValue> {
    let entry = order.get(position);
    let key = entry.and_then(|entry| keys.get(*entry)).cloned();
    key.established("sort positions index the entries")
}

/// Entry `index` of a map's alternating items.
fn entry(map: &Composite, index: usize) -> Option<(&ExpressionValue, &ExpressionValue)> {
    match map.items.get(index.checked_mul(2)?..)? {
        [key, value, ..] => Some((key, value)),
        _ => None,
    }
}

/// The path of `key` under the map's operand path, paid for by the word of
/// the key before it is hashed.
fn key_path(runtime: &mut Runtime, map: &Held, key: &ExpressionValue) -> ExpressionResult<Origin> {
    let Some(path) = map.origin.path() else {
        return Ok(Origin::Computed);
    };
    runtime.meter.work(words(key.logical_bytes()))?;
    let entry = runtime
        .recorder
        .key(path, key.clone(), &mut runtime.meter)?;
    let presence = ExpressionReadKind::Presence;
    runtime
        .recorder
        .read(entry, presence, key, &mut runtime.meter)?;
    Ok(Origin::Path(entry))
}

/// The origin of entry `index`'s value: its recorded path under an operand
/// map, or the part a constructed map kept for it.
fn value_origin(map: &Held, index: usize, path: Origin) -> ExpressionResult<Origin> {
    match &map.origin {
        Origin::Parts(parts) => parts.part(2 * index + 1),
        Origin::Computed | Origin::Path(_) => Ok(path),
    }
}

/// The entries of a map admission typed as one.
fn composite(map: &Held) -> ExpressionResult<Arc<Composite>> {
    let Repr::Map(items) = &map.value.0 else {
        return Err(Error::invariant("admission reads entries only of maps"));
    };
    Ok(items.clone())
}

/// Map `get` or `contains`: a binary search over the canonical key order.
pub(super) fn lookup(
    map: &Held,
    key: &ExpressionValue,
    get: bool,
    runtime: &mut Runtime,
) -> ExpressionResult<Held> {
    let items = composite(map)?;
    let (mut low, mut high) = (0, items.items.len() / 2);
    let mut found = None;
    while low < high {
        let middle = (low + high) / 2;
        runtime.meter.visit(1)?;
        let probe = entry(&items, middle).map(|(key, _)| key.clone());
        let probe = probe.established("binary search stays inside the map")?;
        match compare(probe, key.clone(), &mut runtime.meter)? {
            Ordering::Less => low = middle + 1,
            Ordering::Greater => high = middle,
            Ordering::Equal => {
                found = Some(middle);
                break;
            }
        }
    }
    let origin = key_path(runtime, map, key)?;
    if !get {
        return Ok(Held::computed(ExpressionValue::bool(found.is_some())));
    }
    let Some(index) = found else {
        return Ok(Held::computed(ExpressionValue::none()));
    };
    runtime.meter.allocate(16)?;
    let found = entry(&items, index).map(|(_, value)| value.clone());
    let value = ExpressionValue::some(found.established("a found entry is in the map")?);
    let origin = value_origin(map, index, origin)?;
    let origin = runtime.recorder.parts(vec![origin])?;
    Ok(Held { value, origin })
}

/// `entries(map)`: `[key, value]` records in canonical key order.
pub(super) fn entries(map: &Held, runtime: &mut Runtime) -> ExpressionResult<Held> {
    let items = composite(map)?;
    let (mut output, mut origins) = (Vec::new(), Vec::new());
    let mut next = 0;
    while let Some((key, value)) = entry(&items, next) {
        runtime.meter.work(1)?;
        let origin = key_path(runtime, map, key)?;
        runtime.meter.visit(1)?;
        runtime.meter.allocate(32)?;
        runtime.meter.scratch(8)?;
        output.push(ExpressionValue::entry(key.clone(), value.clone()));
        let origin = value_origin(map, next, origin)?;
        origins.push(runtime.recorder.parts(vec![Origin::Computed, origin])?);
        next += 1;
    }
    runtime.meter.allocate(16)?;
    let origin = runtime.recorder.parts(origins)?;
    Ok(Held {
        value: ExpressionValue::list(output),
        origin,
    })
}
