//! One join node: it reads the region of the right index its left row covers
//! and settles every pair found there. A pair that stopped meeting is simply
//! not emitted again, so losing one runs no callback.
use std::collections::BTreeSet;

use worth_relational::{DerivedReads, IndexQuery};
use worth_value::InlineBytes;

use super::*;
use crate::produce::replay::Request;
use crate::schema::{bounds, grid, grown, ordered_value, UndecidedReason};
use crate::PairStats;

pub(super) fn settle<W: WorthPairProducer>(
    reads: &mut DerivedReads<'_, '_>,
    inputs: &Inputs,
    left: EntityId,
    run: &Callbacks<W>,
) -> Result<(), Unproduced> {
    let mut stats = PairStats::default();
    let open = inputs.left.decided(reads, left)?;
    if let Some(region) = inputs.region(reads, left)? {
        for right in reads.pair_partners(region)? {
            // Each unordered pair of one kind has one row.
            if inputs.pair.joins_itself() && right <= left {
                continue;
            }
            stats.joined += 1;
            let decided = open && inputs.right.decided(reads, right)?;
            let pair = Pair {
                inputs,
                ends: (left, right),
            };
            let answer = match decided {
                true => pair.decide(reads, run, &mut stats)?,
                false => Some(Err(UndecidedReason::Input)),
            };
            if let Some(answer) = answer {
                stats.undecided += u64::from(answer.is_err());
                pair.emit(reads, answer)?;
            }
        }
    }
    stats.retracted = worth_id::usize_to_u64(reads.retracted_rows());
    inputs.meter.add(stats);
    Ok(())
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
            return replay::exact(&key).map(Some);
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
    fn key(&self, part: &[u8]) -> Result<InlineBytes, Unproduced> {
        let (left, right) = self.ends;
        let ends = [left.to_le_bytes(), right.to_le_bytes()].concat();
        InlineBytes::try_new([ends.as_slice(), part].concat()).map_err(refusal)
    }

    fn fetch(
        &self,
        restricted: bool,
    ) -> impl Fn(&mut DerivedReads<'_, '_>, Request) -> Result<Vec<Value>, Unproduced> {
        let (_, right) = self.ends;
        move |reads, request| {
            Ok(match request {
                Request::Field(row, aspect) => {
                    replay::values(reads.pair_field(right, (row, aspect), restricted)?)
                }
                Request::Linked(from, link) => {
                    let released = reads.pair_linked(right, from, link)?;
                    released.into_iter().collect()
                }
                Request::Class(..) | Request::Denied => return Err(reads.undisclosed_link()),
            })
        }
    }

    /// `None` where the callback stores no row. A refusal settles as an
    /// undecided row: refusing the commit would tell its author of a row
    /// they may not see.
    fn decide<W: WorthPairProducer>(
        &self,
        reads: &mut DerivedReads<'_, '_>,
        run: &Callbacks<W>,
        stats: &mut PairStats,
    ) -> Result<Option<Result<Vec<Option<Value>>, UndecidedReason>>, Unproduced> {
        let inputs = self.inputs;
        let ends = (
            end_ref::<W::Left>(self.ends.0)?,
            end_ref::<W::Right>(self.ends.1)?,
        );
        let given = replay::bytes(&true)?;
        let decided =
            replay::decided(reads, (self.key(b"")?, given), self.fetch(false), |fetch| {
                let mut access = PairReads {
                    access: Access {
                        inputs,
                        restricted: false,
                        fetch,
                    },
                    producer: PhantomData,
                };
                (run.decide)(&mut access, ends.0, ends.1)
            })?;
        stats.executions += u64::from(decided.executed);
        stats.early_cutoffs += u64::from(decided.same);
        let open = match decided.answer {
            Ok(Some(open)) => open,
            Ok(None) => return Ok(None),
            Err(reason) => return Ok(Some(Err(UndecidedReason::Refused(reason)))),
        };
        let detail = match inputs.pair.row.detail() {
            Some(at) => Some((usize::from(at), self.detail(reads, run, (&open, ends))?)),
            None => None,
        };
        let mut slots = W::Row::open_slots(open).map_err(refusal)?;
        if let Some((at, value)) = detail
            && let Some(slot) = slots.get_mut(at)
        {
            *slot = value;
        }
        Ok(Some(Ok(slots)))
    }

    /// The restricted payload, a refusal included.
    fn detail<W: WorthPairProducer>(
        &self,
        reads: &mut DerivedReads<'_, '_>,
        run: &Callbacks<W>,
        (open, ends): (&OpenOf<W::Row>, (EndRef<W::Left>, EndRef<W::Right>)),
    ) -> Result<Option<Value>, Unproduced> {
        let inputs = self.inputs;
        let key = (self.key(b"detail")?, replay::bytes(open)?);
        let computed = replay::decided(reads, key, self.fetch(true), |fetch| {
            let access = Access {
                inputs,
                restricted: true,
                fetch,
            };
            let mut access = DetailReads { access, ends };
            payload::<W>(Ok((run.detail)(&mut access, open)?))
        })?;
        match computed.answer {
            Ok(value) => Ok(value),
            Err(reason) => payload::<W>(Err(reason)),
        }
    }

    fn emit(
        &self,
        reads: &mut DerivedReads<'_, '_>,
        answer: Result<Vec<Option<Value>>, UndecidedReason>,
    ) -> Result<(), Unproduced> {
        let (name, layout) = (self.inputs.pair.name(), &self.inputs.output);
        let (left, right) = self.ends;
        let key = self.key(b"")?;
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
