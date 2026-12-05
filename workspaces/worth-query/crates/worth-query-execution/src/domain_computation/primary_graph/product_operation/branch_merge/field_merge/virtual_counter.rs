//! Event evidence for arithmetic using a synthesized comparison base.
use super::super::recursive_base::CounterHistory;
use super::super::removals::SideHistory;
use super::*;

impl FieldMerge<'_> {
    /// The counter algebra compares event-origin sets relative to retained
    /// bases. A virtual snapshot has no events of its own.
    pub(in super::super) fn reconcile_counter<'a>(
        &self,
        policy: ColumnPolicy,
        field: &FieldRef,
        records: CounterRecords,
        values: impl Iterator<Item = WorthQueryComparedValues<'a>>,
    ) -> Result<FieldOutcome, Denial> {
        let mut outcomes = values
            .enumerate()
            .map(|(base, values)| self.reconcile(policy, base, field, values, records));
        let first = outcomes.next().expect("a counter has a recorded base")?;
        for outcome in outcomes {
            if outcome? != first {
                return Ok(FieldOutcome::BothModified);
            }
        }
        Ok(first)
    }

    pub(super) fn comparison_ledgers(
        &self,
        records: CounterRecords,
        field: &FieldRef,
    ) -> Result<(CounterLedger, CounterLedger), Denial> {
        let ranges = [self.regions.target_ranges(), self.regions.source_ranges()];
        if self.regions.virtual_base().is_none() {
            let [target, source] = ranges.map(|one| self.events(records, &one[0], field));
            return Ok((target?, source?));
        }
        let sides = ranges.map(|ranges| SideHistory {
            history: self.history,
            touches: self.touches,
            ranges,
        });
        let (_, [target, source]) = CounterHistory { sides, records }.partition(field)?;
        Ok((target, source))
    }
}
