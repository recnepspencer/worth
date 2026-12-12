//! Home projections derived at the row batch boundary, including replay,
//! redo, and media forks. Only the ledger is authoritative.
use super::{cell, EffectRow, RowChange, RowKey, RowSpace, SystemCluster, AUTHORED};
use crate::Error;
use worth_id::{BranchId, EntityId, SchemaAspectId, SystemTable, TableId};
use worth_value::Value;

pub(crate) const MAX_DESTINATIONS: usize = 256;

// The audit destination is never dispatched. Its prefixes index the
// earliest deadline across all destinations for the Live posture.
pub(crate) const ALL_DESTINATIONS: u64 = u64::MAX;

fn single(cluster: SystemCluster, id: u64) -> RowKey {
    RowKey::system(
        cluster,
        EntityId::new(TableId::new(0), id, 0),
        SchemaAspectId::new(0),
    )
}
pub(crate) fn dead_key(id: u64) -> RowKey {
    single(SystemCluster::EffectDead, id)
}
pub(crate) fn policy_key(rev: u64) -> RowKey {
    single(SystemCluster::EffectPolicy, rev)
}
pub(crate) fn turn_key() -> RowKey {
    single(SystemCluster::EffectTurn, 0)
}

// EntityId compares table, slot, generation. Split the time across
// aspect and item.table so the full unsigned id remains the tie breaker.
fn ordered(cluster: SystemCluster, dest: u64, lane: u32, time: u64, id: u64) -> RowKey {
    let [a, b, c, d, e, f, g, h] = time.to_be_bytes();
    RowKey::system(
        cluster,
        EntityId::new(TableId::new(0), dest, lane),
        SchemaAspectId::new(u32::from_be_bytes([a, b, c, d])),
    )
    .with_item(EntityId::new(
        TableId::new(u32::from_be_bytes([e, f, g, h])),
        id,
        0,
    ))
}
pub(crate) fn due_key(dest: u64, lane: u32, time: u64, id: u64) -> RowKey {
    ordered(SystemCluster::EffectDue, dest, lane, time, id)
}
pub(crate) fn wait_key(anchor: u64, id: u64) -> RowKey {
    ordered(SystemCluster::EffectWait, anchor, 0, 0, id)
}
pub(crate) fn flight_key(dest: u64, owner: u64, id: u64) -> RowKey {
    ordered(SystemCluster::EffectFlight, dest, 0, owner, id)
}

// Ledger entries use table zero. Held markers share the tree but own no
// payload and never enter the live scheduling or operation indexes.
pub(crate) fn held(branch: BranchId) -> RowKey {
    RowKey::system(
        SystemCluster::Effects,
        EntityId::new(SystemTable::BranchTargets.table(), branch.get(), 0),
        SchemaAspectId::new(0),
    )
}

impl EffectRow {
    pub(crate) fn projections(&self) -> [Option<RowKey>; 4] {
        let [state, owner, ..] = self.state;
        if self.origin != 0 {
            let marker = (state == 0).then(|| {
                held(BranchId::new(self.origin)).with_item(EntityId::new(
                    TableId::new(0),
                    self.id,
                    0,
                ))
            });
            return [marker, None, None, None];
        }
        if !self.dispatchable {
            return [None; 4];
        }
        let p = self.progress;
        // A parked operation stays visible even when undo cancels its owner.
        if p.disposition.parked() {
            return [Some(dead_key(self.id)), None, None, None];
        }
        if !matches!(state, 0 | 1 | 2 | 4) {
            return [None; 4];
        }
        if let Some(anchor) = p.waiting_on {
            return [Some(wait_key(anchor, self.id)), None, None, None];
        }
        [
            Some(due_key(
                self.destination,
                u32::from(state != 0),
                p.due,
                self.id,
            )),
            (state == 1).then(|| flight_key(self.destination, owner, self.id)),
            Some(due_key(
                ALL_DESTINATIONS,
                u32::from(state != 0),
                p.due,
                self.id,
            )),
            (state == 1).then(|| flight_key(ALL_DESTINATIONS, owner, self.id)),
        ]
    }
}

pub(crate) fn ordered_time(key: &RowKey) -> u64 {
    (u64::from(key.aspect().get()) << 32) | u64::from(key.item().table().get())
}

impl RowSpace {
    /// Count outstanding releases even if their destinations are disabled.
    pub(crate) fn current_flights(&self, owner: u64) -> Result<u64, Error> {
        let mut count = 0;
        let key = |id| flight_key(ALL_DESTINATIONS, owner, id);
        self.scan(&(key(0)..=key(u64::MAX)), |_, _| count += 1)?;
        Ok(count)
    }

    /// One bounded page starting at the durable cursor. Reserve two slots
    /// for the globally earliest send and question if the page overflows.
    pub(crate) fn destinations(&self, start: u64) -> Result<Vec<u64>, Error> {
        let mut page = Vec::new();
        for (mut low, high) in [(start, ALL_DESTINATIONS), (0, start)] {
            while low < high && page.len() < MAX_DESTINATIONS - 2 {
                let mut found = None;
                self.scan_while(
                    &(due_key(low, 0, 0, 0)..=due_key(high - 1, 1, u64::MAX, u64::MAX)),
                    |key, _| {
                        found = Some(key.entity().slot());
                        Ok(false)
                    },
                )?;
                let Some(dest) = found else { break };
                page.push(dest);
                low = dest + 1;
            }
        }
        Ok(page)
    }

    /// Bind once at insertion, including the delta that installs a new policy.
    fn bind_revision(
        &self,
        change: &mut RowChange,
        setting: Option<&super::Cell>,
    ) -> Result<(Option<EffectRow>, Option<EffectRow>), Error> {
        let before = change
            .before
            .as_ref()
            .map(|v| EffectRow::decode(v.cell()))
            .transpose()?;
        let mut after = change
            .after
            .as_ref()
            .map(|v| EffectRow::decode(v))
            .transpose()?;
        if let Some(row) = after.as_mut()
            && before.is_none()
            && row.dispatchable
        {
            let active = match setting {
                Some(value) => value.clone(),
                None => self
                    .get(&policy_key(0))?
                    .ok_or(Error::Corrupt("missing effect policy"))?
                    .cell()
                    .clone(),
            };
            let [Value::UInt(revision)] = active.as_ref() else {
                return Err(Error::Corrupt("effect policy revision"));
            };
            row.progress.policy = *revision;
            row.progress.revision = 1;
            change.after = Some(row.clone().cell());
        }
        Ok((before, after))
    }

    pub(super) fn project_effects(&self, changes: &mut Vec<RowChange>) -> Result<(), Error> {
        let setting = changes
            .iter()
            .find(|c| c.key == policy_key(0))
            .and_then(|c| c.after.clone());
        let mut extra = Vec::new();
        for change in changes
            .iter_mut()
            .filter(|c| c.key.cluster() == SystemCluster::Effects.id())
        {
            let (before, after) = self.bind_revision(change, setting.as_ref())?;
            let old = before.as_ref().map_or([None; 4], EffectRow::projections);
            let new = after.as_ref().map_or([None; 4], EffectRow::projections);
            for key in old
                .into_iter()
                .flatten()
                .filter(|k| !new.contains(&Some(*k)))
            {
                extra.push(RowChange {
                    key,
                    before: None,
                    after: None,
                    phase: AUTHORED,
                });
            }
            for key in new
                .into_iter()
                .flatten()
                .filter(|k| !old.contains(&Some(*k)))
            {
                extra.push(RowChange {
                    key,
                    before: None,
                    after: Some(cell(vec![])),
                    phase: AUTHORED,
                });
            }
        }
        changes.extend(extra);
        Ok(())
    }
}
