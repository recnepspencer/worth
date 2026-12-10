//! Map construction, lookup, and enumeration as resumable jobs.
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
use std::task::Poll;

use crate::error::{Detail, Error, ExpressionResult};
use crate::width::usize_to_u64;

use super::compare::Comparison;
use super::cost::words;
use super::invariant::Established;
use super::jobs::{ready, Job};
use super::machine::{Held, Runtime};
use super::paths::{ExpressionReadKind, Origin};
use super::value::{Composite, ExpressionValue, Repr};

#[derive(Debug)]
pub(super) struct MapSort {
    keys: Vec<ExpressionValue>,
    values: Vec<Held>,
    /// Entry indices sorted in runs of `width`.
    order: Vec<usize>,
    /// The next pass's runs of `2 * width`.
    merged: Vec<usize>,
    width: usize,
    /// The left run of the current merge starts here.
    start: usize,
    left: usize,
    right: usize,
    placed: usize,
    /// Whether the entry being placed is paid for.
    paid: bool,
    comparison: Option<Comparison>,
}

impl MapSort {
    /// `items` alternate key and value in source order.
    pub(super) fn new(items: Vec<Held>) -> Self {
        let (mut keys, mut values) = (Vec::new(), Vec::new());
        let mut items = items.into_iter();
        while let (Some(key), Some(value)) = (items.next(), items.next()) {
            keys.push(key.value);
            values.push(value);
        }
        let entries = keys.len();
        Self {
            keys,
            values,
            order: (0..entries).collect(),
            merged: vec![0; entries],
            width: 1,
            start: 0,
            left: 0,
            right: 1.min(entries),
            placed: 0,
            paid: false,
            comparison: None,
        }
    }

    pub(super) fn step(&mut self, runtime: &mut Runtime) -> ExpressionResult<Poll<Held>> {
        let entries = self.keys.len();
        loop {
            if self.width >= entries {
                return self.finish(runtime).map(Poll::Ready);
            }
            let meter = &mut runtime.meter;
            if self.start >= entries {
                std::mem::swap(&mut self.order, &mut self.merged);
                self.width *= 2;
                self.start = 0;
                (self.left, self.right, self.placed) = (0, self.width.min(entries), 0);
                continue;
            }
            let middle = (self.start + self.width).min(entries);
            let end = (self.start + 2 * self.width).min(entries);
            if self.placed == end {
                self.start = end;
                self.left = end;
                self.right = (end + self.width).min(entries);
                continue;
            }
            if !self.paid {
                if meter.work(1)?.is_pending() {
                    return Ok(Poll::Pending);
                }
                self.paid = true;
            }
            let take_left = if self.left == middle {
                false
            } else if self.right == end {
                true
            } else {
                let comparison = match self.comparison.take() {
                    Some(comparison) => comparison,
                    None => Comparison::new(self.key(self.left)?, self.key(self.right)?),
                };
                let comparison = self.comparison.insert(comparison);
                let ordering = ready!(comparison.step(meter));
                self.comparison = None;
                if ordering == Ordering::Equal {
                    return Err(Error::new(Detail::InvalidValue("map keys are unique")));
                }
                ordering == Ordering::Less
            };
            let from = if take_left {
                &mut self.left
            } else {
                &mut self.right
            };
            let entry = self.order.get(*from).copied();
            let entry = entry.established("merge positions index the order")?;
            let slot = self.merged.get_mut(self.placed);
            *slot.established("placed entries fit the merged order")? = entry;
            *from += 1;
            self.placed += 1;
            self.paid = false;
        }
    }

    /// The key of the entry at sort position `position`.
    fn key(&self, position: usize) -> ExpressionResult<ExpressionValue> {
        let entry = self.order.get(position);
        let key = entry.and_then(|entry| self.keys.get(*entry)).cloned();
        key.established("sort positions index the entries")
    }

    /// The canonical map; its origin keeps each value's, in entry order.
    fn finish(&mut self, runtime: &mut Runtime) -> ExpressionResult<Held> {
        runtime
            .meter
            .allocate(16 + 16 * usize_to_u64(self.keys.len()))?;
        let (mut items, mut origins) = (Vec::new(), Vec::new());
        for index in &self.order {
            let (Some(key), Some(value)) = (self.keys.get(*index), self.values.get(*index)) else {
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
}

/// Entry `index` of a map's alternating items.
fn entry(map: &Composite, index: usize) -> Option<(&ExpressionValue, &ExpressionValue)> {
    match map.items.get(index.checked_mul(2)?..)? {
        [key, value, ..] => Some((key, value)),
        _ => None,
    }
}

/// The path of `key` under the map's operand path, paid for by `owed`.
fn key_path(
    runtime: &mut Runtime,
    map: &Held,
    key: &ExpressionValue,
    owed: &mut Option<u64>,
) -> ExpressionResult<Poll<Origin>> {
    let Some(path) = map.origin.path() else {
        return Ok(Poll::Ready(Origin::Computed));
    };
    let owed = owed.get_or_insert_with(|| words(key.logical_bytes()));
    ready!(runtime.meter.prepay(owed));
    let entry = runtime
        .recorder
        .key(path, key.clone(), &mut runtime.meter)?;
    let presence = ExpressionReadKind::Presence;
    runtime
        .recorder
        .read(entry, presence, key, &mut runtime.meter)?;
    Ok(Poll::Ready(Origin::Path(entry)))
}

/// The origin of entry `index`'s value: its recorded path under an operand
/// map, or the part a constructed map kept for it.
fn value_origin(map: &Held, index: usize, path: Origin) -> ExpressionResult<Origin> {
    match &map.origin {
        Origin::Parts(parts) => parts.part(2 * index + 1),
        Origin::Computed | Origin::Path(_) => Ok(path),
    }
}

/// Map `get` or `contains`.
#[derive(Debug)]
pub(super) struct Lookup {
    map: Held,
    items: Arc<Composite>,
    key: ExpressionValue,
    get: bool,
    low: usize,
    high: usize,
    comparison: Option<Comparison>,
    /// `Some` once the search ends: the found entry, if any.
    found: Option<Option<usize>>,
    owed: Option<u64>,
}

impl Lookup {
    pub(super) fn job(map: Held, key: ExpressionValue, get: bool) -> Job {
        let Repr::Map(items) = &map.value.0 else {
            unreachable!("admission looks keys up only in maps");
        };
        let items = items.clone();
        Job::Lookup(Box::new(Self {
            high: items.items.len() / 2,
            map,
            items,
            key,
            get,
            low: 0,
            comparison: None,
            found: None,
            owed: None,
        }))
    }

    pub(super) fn step(&mut self, runtime: &mut Runtime) -> ExpressionResult<Poll<Held>> {
        while self.found.is_none() {
            let middle = (self.low + self.high) / 2;
            if let Some(comparison) = &mut self.comparison {
                let ordering = ready!(comparison.step(&mut runtime.meter));
                self.comparison = None;
                match ordering {
                    Ordering::Less => self.low = middle + 1,
                    Ordering::Greater => self.high = middle,
                    Ordering::Equal => self.found = Some(Some(middle)),
                }
            } else if self.low >= self.high {
                self.found = Some(None);
            } else {
                runtime.meter.visit(1)?;
                let probe = entry(&self.items, middle).map(|(key, _)| key.clone());
                let probe = probe.established("binary search stays inside the map")?;
                self.comparison = Some(Comparison::new(probe, self.key.clone()));
            }
        }
        let origin = ready!(key_path(runtime, &self.map, &self.key, &mut self.owed));
        let found = self.found.flatten();
        if !self.get {
            let contained = ExpressionValue::bool(found.is_some());
            return Ok(Poll::Ready(Held::computed(contained)));
        }
        let Some(index) = found else {
            return Ok(Poll::Ready(Held::computed(ExpressionValue::none())));
        };
        runtime.meter.allocate(16)?;
        let found = entry(&self.items, index).map(|(_, value)| value.clone());
        let value = ExpressionValue::some(found.established("a found entry is in the map")?);
        let origin = value_origin(&self.map, index, origin)?;
        let origin = runtime.recorder.parts(vec![origin])?;
        Ok(Poll::Ready(Held { value, origin }))
    }
}

/// `entries(map)`: `[key, value]` records in canonical key order.
#[derive(Debug)]
pub(super) struct Entries {
    map: Held,
    items: Arc<Composite>,
    next: usize,
    /// Whether the entry being produced is paid for.
    paid: bool,
    owed: Option<u64>,
    output: Vec<ExpressionValue>,
    origins: Vec<Origin>,
}

impl Entries {
    pub(super) fn job(map: Held) -> Job {
        let Repr::Map(items) = &map.value.0 else {
            unreachable!("admission enumerates only maps");
        };
        let items = items.clone();
        Job::Entries(Box::new(Self {
            map,
            items,
            next: 0,
            paid: false,
            owed: None,
            output: Vec::new(),
            origins: Vec::new(),
        }))
    }

    pub(super) fn step(&mut self, runtime: &mut Runtime) -> ExpressionResult<Poll<Held>> {
        let items = self.items.clone();
        while let Some((key, value)) = entry(&items, self.next) {
            if !self.paid {
                if runtime.meter.work(1)?.is_pending() {
                    return Ok(Poll::Pending);
                }
                self.paid = true;
            }
            let origin = ready!(key_path(runtime, &self.map, key, &mut self.owed));
            (self.paid, self.owed) = (false, None);
            runtime.meter.visit(1)?;
            runtime.meter.allocate(32)?;
            runtime.meter.scratch(8)?;
            self.output
                .push(ExpressionValue::entry(key.clone(), value.clone()));
            let origin = value_origin(&self.map, self.next, origin)?;
            let origin = runtime.recorder.parts(vec![Origin::Computed, origin])?;
            self.origins.push(origin);
            self.next += 1;
        }
        runtime.meter.allocate(16)?;
        let origin = runtime.recorder.parts(std::mem::take(&mut self.origins))?;
        let value = ExpressionValue::list(std::mem::take(&mut self.output));
        Ok(Poll::Ready(Held { value, origin }))
    }
}
