//! A virtual counter holds the union of the real bases' authored origins.
use std::collections::{BTreeMap, BTreeSet};

use worth_merge_algebra::reconciler::{reconcile_counter, CounterDenial};
use worth_relational::facade::identity::KindId;

use super::record::{SynthesizedRecord, VirtualRecord};
use super::Denial;
use crate::domain_computation::primary_graph::product_operation::branch_merge::{
    counters::{count, ledger, ranked, CounterLedger, CounterRecords},
    policies::{ColumnPolicy, FieldRef},
    removals::SideHistory,
};

/// The same retained origin ranges as the outer merge, on both sides.
pub(in super::super) struct CounterHistory<'a, 'records> {
    pub(in super::super) sides: [SideHistory<'a, 'records>; 2],
    pub(in super::super) records: CounterRecords,
}

impl<R: VirtualRecord> SynthesizedRecord<R> {
    pub(in super::super) fn account_counters(
        &mut self,
        first_base: Option<&R>,
        history: CounterHistory<'_, '_>,
        policy: impl Fn(KindId, &FieldRef) -> ColumnPolicy,
    ) -> Result<(), Denial> {
        let columns: BTreeSet<_> = self
            .0
            .iter()
            .flatten()
            .flat_map(|row| {
                row.fields()
                    .keys()
                    .filter_map(|key| policy(row.kind(), key).counter.map(|_| key.clone()))
            })
            .collect();
        for field in columns {
            let row = self
                .0
                .iter()
                .flatten()
                .next()
                .expect("a live row held the field");
            let ty = policy(row.kind(), &field)
                .counter
                .expect("the column is a counter");
            let base = first_base.and_then(|row| row.fields().get(&field));
            let (additional, _) = history.partition(&field)?;
            let (left, right) = ranked(&additional, &CounterLedger::new());
            let (minimum, maximum) = ty.range();
            let value = reconcile_counter(count(base)?, &left, &right, minimum, maximum).map_err(
                |cause| match cause {
                    CounterDenial::ForeignEvents => Denial::HistoryUnavailable,
                    CounterDenial::OutOfRange => Denial::CounterOverflow {
                        field: field.field.as_str().to_owned(),
                    },
                },
            )?;
            let image = ty.value(value).ok_or(Denial::RecordUnreadable)?;
            for row in self.0.iter_mut().flatten() {
                if !value.is_zero() || row.fields().contains_key(&field) {
                    row.fields_mut().insert(field.clone(), image.clone());
                }
            }
        }
        self.0.dedup();
        Ok(())
    }
}

impl CounterHistory<'_, '_> {
    /// Origins since the first base, minus those outside every base, are the
    /// origins the virtual base adds to the first base.
    pub(in super::super) fn partition(
        &self,
        field: &FieldRef,
    ) -> Result<(CounterLedger, [CounterLedger; 2]), Denial> {
        let [target, source] = self.sides.map(|side| {
            let events = |range| ledger(side.history, range, side.touches, self.records, field);
            let (first, rest) = side
                .ranges
                .split_first()
                .expect("a virtual base has inputs");
            let first = events(first)?.into_iter().collect::<BTreeMap<_, _>>();
            let mut exclusive = first.clone();
            for range in rest {
                let events = events(range)?.into_iter().collect::<BTreeMap<_, _>>();
                exclusive.retain(|id, weight| events.get(id) == Some(weight));
            }
            let common = first
                .into_iter()
                .filter(|(id, _)| !exclusive.contains_key(id))
                .collect::<CounterLedger>();
            Ok::<_, Denial>((common, exclusive.into_iter().collect()))
        });
        let ((target, target_only), (source, source_only)) = (target?, source?);
        if target == source {
            Ok((target, [target_only, source_only]))
        } else {
            Err(Denial::HistoryUnavailable)
        }
    }
}
