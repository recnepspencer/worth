//! One ordered seek per enabled lane. The persisted turn advances in
//! the reservation delta, including when a worker dies before release.
use super::{ledger::record, occurrence::tick_of, Home};
use worth_id::BranchId;
use worth_relational::{admit, FireScheduleOp};
use worth_relational::{cell, turn_key, LoggedWrite};
use worth_relational::{DbRoot, RootDelta};
use worth_relational::{EffectPosture, EffectRecord, EffectRetry, Error};
use worth_relational::{ALL_DESTINATIONS, MAX_DESTINATIONS};
use worth_signal::Tick;
use worth_value::{Timestamp, Value};

/// A single published root sampled at one authority instant. A deadline
/// is a hint to try work, never permission to fire or dispatch.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WorkDue {
    pub now: Tick,
    pub schedules: Option<Tick>,
    pub effects: Option<Tick>,
    pub lease: Option<Tick>,
}

/// A global deadline outside the bounded page is a fallback. Taking it
/// must advance past the page just searched, not restart at the fallback.
pub(super) struct Page {
    pub(super) lanes: Vec<(u64, u32)>,
    scanned: Option<(usize, (u64, u32))>,
}

impl Page {
    pub(super) fn turn(&self, index: usize, lane: (u64, u32)) -> LoggedWrite {
        let (dest, lane) = match self.scanned {
            Some((last, end)) if index > last => end,
            _ => lane,
        };
        LoggedWrite::authored(
            turn_key(),
            Some(cell(vec![Value::UInt(dest), Value::UInt(u64::from(lane))])),
        )
    }
}

pub(super) fn decode_turn(fields: &[Value]) -> Result<(u64, u64), Error> {
    match fields {
        [Value::UInt(dest), Value::UInt(lane)] if *lane <= 1 && *dest != ALL_DESTINATIONS => {
            Ok((*dest, *lane))
        }
        _ => Err(Error::Corrupt("effect turn")),
    }
}

/// A deadline read needs only the two global indexes when all providers
/// are enabled. Only a reservation needs the persisted turn.
pub(super) fn lanes(root: &DbRoot, incarnation: u64, rotate: bool) -> Result<Page, Error> {
    let rows = &root.home_rows;
    let posture = EffectPosture::of(rows)?;
    let last = if rotate && let Some(turn) = rows.get(&turn_key())? {
        Some(decode_turn(turn.cell().fields()?)?)
    } else {
        None
    };
    let mut end = None;
    let destinations = match posture {
        EffectPosture::Inert => Vec::new(),
        EffectPosture::Scoped(set) => set
            .into_iter()
            .filter(|dest| *dest != ALL_DESTINATIONS)
            .collect(),
        EffectPosture::Live => {
            if !rotate {
                return Ok(Page {
                    lanes: vec![(ALL_DESTINATIONS, 0), (ALL_DESTINATIONS, 1)],
                    scanned: None,
                });
            }
            let start = last.map_or(0, |(dest, lane)| {
                if lane == 0 {
                    dest
                } else {
                    dest.saturating_add(1)
                }
            });
            let mut page = rows.destinations(start)?;
            if page.len() == MAX_DESTINATIONS - 2 {
                end = page.last().map(|&d| (d, 1));
                // A page of future deadlines must not hide ready work.
                for lane in [0, 1] {
                    if let Some((_, id)) =
                        first(root, incarnation, ALL_DESTINATIONS, lane, u64::MAX)?
                    {
                        page.push(record(root, id)?.intent().destination);
                    }
                }
            }
            page.sort_unstable();
            page.dedup();
            page
        }
    };
    let mut lanes: Vec<_> = destinations
        .into_iter()
        .flat_map(|d| [(d, 0), (d, 1)])
        .collect();
    if let Some(cursor) = last {
        let start = lanes.partition_point(|&(dest, lane)| (dest, u64::from(lane)) <= cursor);
        lanes.rotate_left(start);
    }
    let scanned = end.and_then(|end| {
        lanes
            .iter()
            .position(|&lane| lane == end)
            .map(|index| (index, end))
    });
    Ok(Page { lanes, scanned })
}

pub(super) fn first(
    root: &DbRoot,
    incarnation: u64,
    dest: u64,
    lane: u32,
    until: u64,
) -> Result<Option<(u64, u64)>, Error> {
    let rows = &root.home_rows;
    let mut found = None;
    // An old boot has no renewable leases, including the one a deferred
    // open has not logged yet. Skip all live claims by prefix.
    if lane == 1
        && let Some(last) = incarnation.checked_sub(1)
    {
        rows.scan_while(
            &(worth_relational::flight_key(dest, 0, 0)
                ..=worth_relational::flight_key(dest, last, u64::MAX)),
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
        &(worth_relational::due_key(dest, lane, 0, 0)
            ..=worth_relational::due_key(dest, lane, until, u64::MAX)),
        |key, _| {
            let time = worth_relational::ordered_time(key);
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
        let (branch, writes, effects) = match delta {
            RootDelta::Commit(commit, _) => (commit.branch, &mut commit.home, &commit.effects),
            RootDelta::Move {
                branch,
                home,
                effects,
                ..
            } => (*branch, home, &*effects),
            RootDelta::Home { writes, effects } => (worth_relational::MAIN, writes, &*effects),
            RootDelta::Delete { .. } | RootDelta::Fork { .. } | RootDelta::Incarnation { .. } => {
                return Ok(())
            }
        };
        // Held intents never dispatch. Even the first intent in a Home must
        // not install or rotate the shared retry policy from a preview.
        if !effects.is_empty() && base.reference(branch)?.is_live() {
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
    /// Observe the installation of a new durable work basis. Reading the
    /// cursor before the indexes ensures a concurrent publication wakes us.
    pub fn work_revisions(&self) -> worth_signal::DeliveryCursor<()> {
        self.shared.revisions.cursor()
    }

    /// Observe deadlines on one root, skipping the provider indexes when
    /// the caller has no driver or its provider lane is occupied.
    pub fn work_due(&self, branch: BranchId, with_effects: bool) -> Result<WorkDue, Error> {
        admit::<FireScheduleOp>(&self.shared.admission)?;
        let root = self.root()?;
        let now = self.now()?;
        let tick = tick_of(now);
        Ok(WorkDue {
            now: tick,
            schedules: Self::schedule_deadline(&root, branch, tick)?,
            effects: if with_effects {
                self.effect_deadline(&root)?.map(tick_of)
            } else {
                None
            },
            lease: root.home_rows.lease_expiry(now)?.map(tick_of),
        })
    }

    pub fn next_due(&self) -> Result<Option<Timestamp>, Error> {
        self.effect_deadline(&*self.root()?)
    }

    fn effect_deadline(&self, root: &DbRoot) -> Result<Option<Timestamp>, Error> {
        let mut earliest = None;
        for (d, l) in lanes(root, self.incarnation(), false)?.lanes {
            if let Some((time, _)) = first(root, self.incarnation(), d, l, u64::MAX)? {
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
        root.home_rows.scan_while(
            &(worth_relational::dead_key(start)..=worth_relational::dead_key(u64::MAX)),
            |key, _| {
                out.push(record(&root, key.entity().slot())?);
                Ok(out.len() < usize::from(limit))
            },
        )?;
        Ok(out)
    }
    pub fn due_effects(&self, limit: usize) -> Result<Vec<EffectRecord>, Error> {
        let mut out = Vec::new();
        if limit == 0 {
            return Ok(out);
        }
        let root = self.root()?;
        let now = self.effect_time()?;
        for (dest, lane) in lanes(&root, self.incarnation(), true)?.lanes {
            if lane != 0 {
                continue;
            }
            root.home_rows.scan_while(
                &(worth_relational::due_key(dest, 0, 0, 0)
                    ..=worth_relational::due_key(dest, 0, now, u64::MAX)),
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
