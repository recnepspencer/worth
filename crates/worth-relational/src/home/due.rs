//! One ordered seek per enabled lane. The persisted turn advances in
//! the reservation delta, including when a worker dies before release.
use super::{effects::record, Home};
use crate::commit::{DbRoot, RootDelta};
use crate::rows::{cell, dead_key, due_key, flight_key, turn_key, LoggedWrite};
use crate::{EffectPosture, EffectRecord, EffectRetry, Error};
use worth_value::{Timestamp, Value};

pub(super) fn lanes(root: &DbRoot) -> Result<Vec<(u64, u32)>, Error> {
    let rows = &root.home_rows;
    let destinations = match EffectPosture::of(rows)? {
        EffectPosture::Inert => return Ok(Vec::new()),
        EffectPosture::Scoped(set) => set.into_iter().collect(),
        EffectPosture::Live => rows.destinations()?,
    };
    let mut lanes: Vec<_> = destinations
        .into_iter()
        .flat_map(|d| [(d, 0), (d, 1)])
        .collect();
    if let Some(turn) = rows.get(&turn_key())? {
        let [Value::UInt(d), Value::UInt(l)] = turn.cell().as_ref() else {
            return Err(Error::Corrupt("effect turn"));
        };
        let start = lanes.partition_point(|&(dest, lane)| (dest, u64::from(lane)) <= (*d, *l));
        lanes.rotate_left(start);
    }
    Ok(lanes)
}

pub(super) fn turn(dest: u64, lane: u32) -> LoggedWrite {
    LoggedWrite::authored(
        turn_key(),
        Some(cell(vec![Value::UInt(dest), Value::UInt(u64::from(lane))])),
    )
}

pub(super) fn first(
    root: &DbRoot,
    dest: u64,
    lane: u32,
    until: u64,
) -> Result<Option<(u64, u64)>, Error> {
    let rows = &root.home_rows;
    let mut found = None;
    // An old boot has no renewable leases. Skip all live claims by prefix.
    if lane == 1
        && let Some(last) = root.incarnation.get().checked_sub(1)
    {
        rows.scan_while(
            &(flight_key(dest, 0, 0)..=flight_key(dest, last, u64::MAX)),
            |key, _| {
                found = Some((0, key.item().slot()));
                Ok(false)
            },
        )?;
        if found.is_some() {
            return Ok(found);
        }
    }
    rows.scan_while(
        &(due_key(dest, lane, 0, 0)..=due_key(dest, lane, until, u64::MAX)),
        |key, _| {
            let time = crate::rows::ordered_time(key);
            found = Some((time, key.item().slot()));
            Ok(false)
        },
    )?;
    Ok(found)
}

pub(super) fn timestamp(time: u64) -> Result<Timestamp, Error> {
    Ok(Timestamp::from_unix_micros(
        i64::try_from(time).map_err(|_| Error::Corrupt("effect time"))?,
    ))
}

impl Home {
    pub(super) fn bind_effect_policy(
        &self,
        base: &DbRoot,
        delta: &mut RootDelta,
    ) -> Result<(), Error> {
        let (writes, effects) = match delta {
            RootDelta::Commit(commit, _) => (&mut commit.home, &commit.effects),
            RootDelta::Move { home, effects, .. } => (home, &*effects),
            RootDelta::Home { writes, effects } => (writes, &*effects),
            RootDelta::Delete { .. } | RootDelta::Fork { .. } | RootDelta::Incarnation { .. } => {
                return Ok(())
            }
        };
        if !effects.is_empty() {
            EffectRetry::install(
                &base.home_rows,
                self.shared.config.effect_retry,
                writes,
                self.now()?,
            )?;
        }
        Ok(())
    }
    pub(super) fn effect_time(&self) -> Result<u64, Error> {
        Ok(u64::try_from(self.now()?.unix_micros()).unwrap_or(0))
    }
    pub fn next_due(&self) -> Result<Option<Timestamp>, Error> {
        let root = self.root()?;
        let mut earliest = None;
        for (d, l) in lanes(&root)? {
            if let Some((time, _)) = first(&root, d, l, u64::MAX)? {
                earliest = Some(earliest.map_or(time, |v: u64| v.min(time)));
                if time == 0 {
                    break;
                }
            }
        }
        earliest.map(timestamp).transpose()
    }
    pub fn dead_letters(&self, after: Option<u64>, limit: u16) -> Result<Vec<EffectRecord>, Error> {
        let mut out = Vec::new();
        if limit == 0 || after == Some(u64::MAX) {
            return Ok(out);
        }
        let root = self.root()?;
        let start = after.map_or(0, |v| v + 1);
        root.home_rows
            .scan_while(&(dead_key(start)..=dead_key(u64::MAX)), |key, _| {
                out.push(record(&root, key.entity().slot())?);
                Ok(out.len() < usize::from(limit))
            })?;
        Ok(out)
    }
    pub fn due_effects(&self, limit: usize) -> Result<Vec<EffectRecord>, Error> {
        let mut out = Vec::new();
        if limit == 0 {
            return Ok(out);
        }
        let root = self.root()?;
        let now = self.effect_time()?;
        for (dest, lane) in lanes(&root)? {
            if lane != 0 {
                continue;
            }
            root.home_rows.scan_while(
                &(due_key(dest, 0, 0, 0)..=due_key(dest, 0, now, u64::MAX)),
                |key, _| {
                    out.push(record(&root, key.item().slot())?);
                    Ok(out.len() < limit)
                },
            )?;
            if out.len() == limit {
                break;
            }
        }
        Ok(out)
    }
}
