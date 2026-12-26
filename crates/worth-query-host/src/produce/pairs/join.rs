//! Parent join node publishes partner membership as dynamic keyed child nodes;
//! each `(left, right)` pair decides and optionally prices in its own tracked
//! `worth-signal` node with zero sibling replay.
use std::collections::BTreeSet;

use worth_relational::{DerivedReads, IndexQuery};
use worth_value::InlineBytes;

use super::*;
use crate::schema::{bounds, grid, grown, ordered_value, UndecidedReason};
use crate::PairStats;

pub(super) const TAG_DECIDE: u8 = 0;
pub(super) const TAG_DETAIL: u8 = 1;

pub(super) fn spawn_partners(
    reads: &mut DerivedReads<'_, '_>,
    inputs: &Inputs,
    left: EntityId,
) -> Result<(), Unproduced> {
    let mut joined = 0u64;
    if let Some(region) = inputs.region(reads, left)? {
        for right in reads.pair_partners(region)? {
            // Each unordered pair of one kind has one row.
            if inputs.pair.joins_itself() && right <= left {
                continue;
            }
            joined += 1;
            let key = child_key(TAG_DECIDE, right)?;
            let payload = fetch::bytes(&right)?;
            reads.spawn_child(key, payload)?;
        }
    }
    if joined != 0 {
        inputs.meter.add(PairStats {
            joined,
            ..Default::default()
        });
    }
    Ok(())
}

pub(super) fn settle_child<W: WorthPairProducer>(
    reads: &mut DerivedReads<'_, '_>,
    inputs: &Inputs,
    left: EntityId,
    key: &[u8],
    payload: &[u8],
    run: &Callbacks<W>,
) -> Result<(), Unproduced> {
    match key.first().copied() {
        Some(TAG_DECIDE) => {
            let right: EntityId = fetch::stored(payload)?;
            Pair {
                inputs,
                ends: (left, right),
            }
            .decide(reads, run)
        }
        Some(TAG_DETAIL) => {
            let (right, open): (EntityId, OpenOf<W::Row>) = fetch::stored(payload)?;
            Pair {
                inputs,
                ends: (left, right),
            }
            .detail(reads, run, open)
        }
        _ => Err(Unproduced::refused("unknown pair child node kind")),
    }
}

fn child_key(tag: u8, right: EntityId) -> Result<InlineBytes, Unproduced> {
    let mut bytes = Vec::with_capacity(1 + EntityId::WIRE_BYTES);
    bytes.push(tag);
    bytes.extend_from_slice(&right.to_le_bytes());
    InlineBytes::try_new(bytes).map_err(refusal)
}

impl Joined {
    fn decided(&self, reads: &mut DerivedReads<'_, '_>, row: EntityId) -> Result<bool, Unproduced> {
        match self.status {
            Some(status) => Ok(reads.pair_key(row, status)?.is_none()),
            None => Ok(true),
        }
    }
}

impl Inputs {
    /// What `left` covers of the right index: its padded box inside its own
    /// partition, or its exact key. `None` while it is not placed.
    fn region(
        &self,
        reads: &mut DerivedReads<'_, '_>,
        left: EntityId,
    ) -> Result<Option<IndexQuery>, Unproduced> {
        let (area, keys) = self.left.placed();
        let mut read = |at: usize| {
            let slot = self.left.row.slot(at).map_err(refusal)?;
            let cell = reads.pair_key(left, slot.aspect)?;
            slot.value(cell.as_deref().unwrap_or_default())
                .map_err(refusal)
        };
        let area = area.map(&mut read).transpose()?;
        let keys = keys.into_iter().map(read).collect::<Result<Vec<_>, _>>()?;
        let Some(keys) = keys.into_iter().collect::<Option<Vec<_>>>() else {
            return Ok(None);
        };
        let IndexPlan::Spatial { axes, .. } = self.left.plan else {
            let key =
                ordered_value(&keys).ok_or_else(|| Unproduced::refused("invalid join key"))?;
            return fetch::exact(&key).map(Some);
        };
        let Some(area) = area.flatten().as_ref().and_then(|area| bounds(area, axes)) else {
            return Ok(None);
        };
        let area = grown(area, self.pair.pad.unwrap_or_default());
        let key = match keys.first() {
            Some(key) => key.ordered_key(),
            None => Some(Vec::new()),
        };
        let query = grid(area).zip(key);
        let (cover, key) = query.ok_or_else(|| Unproduced::refused("invalid join box"))?;
        Ok(Some(IndexQuery::Overlap(cover, area, key)))
    }
}

struct Pair<'a> {
    inputs: &'a Inputs,
    ends: (EntityId, EntityId),
}

impl Pair<'_> {
    fn row_key(&self) -> Result<InlineBytes, Unproduced> {
        let (left, right) = self.ends;
        InlineBytes::try_new([left.to_le_bytes(), right.to_le_bytes()].concat()).map_err(refusal)
    }

    fn decide<W: WorthPairProducer>(
        &self,
        reads: &mut DerivedReads<'_, '_>,
        run: &Callbacks<W>,
    ) -> Result<(), Unproduced> {
        let (left, right) = self.ends;
        let ready =
            self.inputs.left.decided(reads, left)? && self.inputs.right.decided(reads, right)?;
        if !ready {
            self.inputs.meter.add(PairStats {
                undecided: 1,
                ..Default::default()
            });
            return self.emit(reads, Err(UndecidedReason::Input));
        }
        let ends = (end_ref::<W::Left>(left)?, end_ref::<W::Right>(right)?);
        let result = {
            let mut forward = |op| direct_pair(reads, right, false, op);
            let mut access = PairReads {
                access: Access {
                    inputs: self.inputs,
                    restricted: false,
                    read: &mut forward,
                },
                producer: PhantomData,
            };
            (run.decide)(&mut access, ends.0, ends.1)
        };
        let answer = match result {
            Ok(answer) => Ok(answer),
            Err(error) => Err(error.into_refusal()?),
        };
        let mut stats = PairStats {
            executions: 1,
            pair_evaluations: 1,
            ..Default::default()
        };
        match answer {
            Ok(Some(open)) => {
                self.inputs.meter.add(stats);
                if self.inputs.pair.row.detail().is_some() {
                    let key = child_key(TAG_DETAIL, right)?;
                    let payload = fetch::bytes(&(right, open))?;
                    reads.spawn_child(key, payload)
                } else {
                    let slots = W::Row::open_slots(open).map_err(refusal)?;
                    self.emit(reads, Ok(slots))
                }
            }
            Ok(None) => {
                self.inputs.meter.add(stats);
                Ok(())
            }
            Err(reason) => {
                stats.undecided = 1;
                self.inputs.meter.add(stats);
                self.emit(reads, Err(UndecidedReason::Refused(reason)))
            }
        }
    }

    fn detail<W: WorthPairProducer>(
        &self,
        reads: &mut DerivedReads<'_, '_>,
        run: &Callbacks<W>,
        open: OpenOf<W::Row>,
    ) -> Result<(), Unproduced> {
        let (left, right) = self.ends;
        let ends = (end_ref::<W::Left>(left)?, end_ref::<W::Right>(right)?);
        let result = {
            let mut forward = |op| direct_pair(reads, right, true, op);
            let access = Access {
                inputs: self.inputs,
                restricted: true,
                read: &mut forward,
            };
            let mut access = DetailReads { access, ends };
            (run.detail)(&mut access, &open)
        };
        let detail = match result {
            Ok(val) => payload::<W>(Ok(val))?,
            Err(error) => payload::<W>(Err(error.into_refusal()?))?,
        };
        let mut slots = W::Row::open_slots(open).map_err(refusal)?;
        if let Some(at) = self.inputs.pair.row.detail().map(usize::from)
            && let Some(slot) = slots.get_mut(at)
        {
            *slot = detail;
        }
        self.emit(reads, Ok(slots))
    }

    fn emit(
        &self,
        reads: &mut DerivedReads<'_, '_>,
        answer: Result<Vec<Option<Value>>, UndecidedReason>,
    ) -> Result<(), Unproduced> {
        let (name, layout) = (self.inputs.pair.name(), &self.inputs.output);
        let (left, right) = self.ends;
        let key = self.row_key()?;
        let ends = [Value::Entity(left), Value::Entity(right)];
        let mut fields = Vec::new();
        let mut slots = answer.unwrap_or_else(|reason| {
            for (side, end) in ends.iter().enumerate() {
                fields.push((aspect_id(name, "gap", side), vec![end.clone()]));
            }
            let status = vec![Value::Bytes(key.clone()), Value::text(reason.stored())];
            fields.push((aspect_id(name, "status", 0), status));
            vec![None; layout.slots.len()]
        });
        for (at, end) in self.inputs.sides().into_iter().zip(ends) {
            if let Some(slot) = slots.get_mut(at) {
                *slot = Some(end);
            }
        }
        for (slot, value) in layout.slots.iter().zip(slots) {
            if let Some(value) = value {
                fields.push((slot.aspect, slot.cell(&value).map_err(refusal)?));
            }
        }
        reads.emit_witnessed(layout.table, key, fields, BTreeSet::from([left, right]))
    }
}

fn direct_pair(
    reads: &mut DerivedReads<'_, '_>,
    right: EntityId,
    restricted: bool,
    op: ReadOp,
) -> Result<Vec<Value>, Unproduced> {
    Ok(match op {
        ReadOp::Field(row, aspect) => {
            fetch::values(reads.pair_field(right, (row, aspect), restricted)?)
        }
        ReadOp::Linked(from, link) => reads.pair_linked(right, from, link)?.into_iter().collect(),
        ReadOp::Class(..) | ReadOp::Denied => return Err(reads.undisclosed_link()),
    })
}
