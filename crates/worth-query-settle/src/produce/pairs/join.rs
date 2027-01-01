//! Parent join node publishes partner membership as dynamic keyed child nodes;
//! each `(left, right)` pair decides and optionally prices in its own tracked
//! `worth-signal` node with zero sibling replay.
use std::collections::BTreeSet;

use worth_relational::{DerivedReads, IndexQuery, ProducerDefect, Refusal};
use worth_value::RawBytes;

use super::{codec, dispatch, end_ref, fetch, Callbacks, Inputs, Joined};
use crate::produce::dispatch::Source;
use crate::schema::{bounds, grid, grown, ordered_value, UndecidedReason};
use crate::SettledWork;
use worth_id::EntityId;
use worth_query_decl::lowering::{WorthPairProducer, WorthSettledRow};
use worth_query_decl::{lowering::DetailPayload, lowering::OpenOf};
use worth_relational::ProducerStop;
use worth_value::Value;

pub(super) const TAG_DECIDE: u8 = 0;
pub(super) const TAG_DETAIL: u8 = 1;

pub(super) fn spawn_partners(
    reads: &mut DerivedReads<'_, '_>,
    inputs: &Inputs,
    left: EntityId,
) -> Result<(), ProducerStop> {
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
        inputs.meter.add(SettledWork {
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
) -> Result<(), ProducerStop> {
    let (tag, right) = child_parts(key).ok_or(ProducerDefect::Codec)?;
    reads.disclosed_by(BTreeSet::from([left, right]), tag == TAG_DETAIL);
    let pair = Pair {
        inputs,
        ends: (left, right),
    };
    match tag {
        TAG_DECIDE => pair.decide(reads, run),
        TAG_DETAIL => {
            let (_, open): (EntityId, OpenOf<W::Row>) = fetch::stored(payload)?;
            pair.detail(reads, run, open)
        }
        _ => Err(ProducerDefect::Codec.into()),
    }
}

fn child_key(tag: u8, right: EntityId) -> Result<RawBytes, ProducerStop> {
    let mut bytes = Vec::with_capacity(1 + EntityId::WIRE_BYTES);
    bytes.push(tag);
    bytes.extend_from_slice(&right.to_le_bytes());
    Ok(RawBytes::try_new(bytes).map_err(codec)?)
}

/// The stage and the right end a [`child_key`] names.
fn child_parts(key: &[u8]) -> Option<(u8, EntityId)> {
    let (tag, right) = key.split_first()?;
    let right = EntityId::from_le_bytes(right.try_into().ok()?);
    Some((*tag, right))
}

impl Joined {
    fn decided(
        &self,
        reads: &mut DerivedReads<'_, '_>,
        row: EntityId,
    ) -> Result<bool, ProducerStop> {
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
    ) -> Result<Option<IndexQuery>, ProducerStop> {
        let (area, keys) = self.left.plan.join_fields();
        let mut read = |at: usize| {
            let slot = self.left.row.slot(at).map_err(codec)?;
            let cell = reads.pair_key(left, slot.aspect())?;
            let value = slot.value(cell.as_deref().unwrap_or_default());
            Ok::<_, ProducerStop>(value.map_err(codec)?)
        };
        let area = area.map(&mut read).transpose()?;
        let keys = keys.into_iter().map(read).collect::<Result<Vec<_>, _>>()?;
        let Some(keys) = keys.into_iter().collect::<Option<Vec<_>>>() else {
            return Ok(None);
        };
        let Some((_, _, _, axes)) = self.left.plan.spatial() else {
            let key = ordered_value(&keys).ok_or(ProducerDefect::Codec)?;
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
        let (cover, key) = query.ok_or(ProducerDefect::Codec)?;
        Ok(Some(IndexQuery::Overlap(cover, area, key)))
    }
}

struct Pair<'a> {
    inputs: &'a Inputs,
    ends: (EntityId, EntityId),
}

impl Pair<'_> {
    fn row_key(&self) -> Result<RawBytes, ProducerStop> {
        let (left, right) = self.ends;
        let key = [left.to_le_bytes(), right.to_le_bytes()].concat();
        Ok(RawBytes::try_new(key).map_err(codec)?)
    }

    fn decide<W: WorthPairProducer>(
        &self,
        reads: &mut DerivedReads<'_, '_>,
        run: &Callbacks<W>,
    ) -> Result<(), ProducerStop> {
        let (left, right) = self.ends;
        let ready =
            self.inputs.left.decided(reads, left)? && self.inputs.right.decided(reads, right)?;
        if !ready {
            self.inputs.meter.add(SettledWork {
                undecided: 1,
                ..Default::default()
            });
            return self.emit(reads, Err(UndecidedReason::Input));
        }
        let ends = (end_ref::<W::Left>(left)?, end_ref::<W::Right>(right)?);
        let answer = dispatch::evaluate(
            &self.inputs.open,
            Source::Pair {
                inputs: self.inputs,
                reads,
                right,
                restricted: false,
            },
            |access| (run.decide)(access, ends.0, ends.1),
        )?;
        reads.record_pair_check();
        let mut stats = SettledWork {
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
                    let slots = W::Row::open_slots(open).map_err(codec)?;
                    self.emit(reads, Ok(slots))
                }
            }
            Ok(None) => {
                self.inputs.meter.add(stats);
                Ok(())
            }
            Err(refusal) => {
                stats.undecided = 1;
                self.inputs.meter.add(stats);
                let refusal = Refusal::encode(&refusal)?;
                self.emit(reads, Err(UndecidedReason::Refused(refusal)))
            }
        }
    }

    fn detail<W: WorthPairProducer>(
        &self,
        reads: &mut DerivedReads<'_, '_>,
        run: &Callbacks<W>,
        open: OpenOf<W::Row>,
    ) -> Result<(), ProducerStop> {
        let (left, right) = self.ends;
        let ends = (end_ref::<W::Left>(left)?, end_ref::<W::Right>(right)?);
        let answer = dispatch::evaluate(
            &self.inputs.detail,
            Source::Pair {
                inputs: self.inputs,
                reads,
                right,
                restricted: true,
            },
            |access| (run.detail)(access, ends.0, ends.1, &open),
        )?;
        let detail = <W::Row as WorthSettledRow>::Detail::stored(answer).map_err(codec)?;
        let mut slots = W::Row::open_slots(open).map_err(codec)?;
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
    ) -> Result<(), ProducerStop> {
        let (name, layout) = (self.inputs.pair.name(), &self.inputs.output);
        let (left, right) = self.ends;
        let key = self.row_key()?;
        let [a, b] = self.inputs.sides();
        super::super::settled::emit_settled(
            reads,
            (name, layout),
            key,
            [(a, Value::Entity(left)), (b, Value::Entity(right))],
            answer,
            BTreeSet::from([left, right]),
        )
    }
}
