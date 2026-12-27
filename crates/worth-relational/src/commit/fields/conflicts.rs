//! All speculative readers run before the first stage. Index their
//! predicates once, then feed only newly accepted writes (including retries).
use super::{FieldChanges, FieldReads, FieldSnapshot};
use crate::indexes::IndexProbe;
use crate::regions::{Extent, ImageAt, Lane, RowCrossing, RowRegions};
use crate::rows::RowKey;
use std::collections::{BTreeMap, BTreeSet};
use worth_ptree::{HeapNodeStore, RegionEdit, RegionIndex};

type Watch = (usize, usize); // item, probe within that item

#[derive(Default)]
pub(super) struct Wave {
    pending: Vec<RegionEdit<RowRegions, Watch>>,
    regions: Option<RegionIndex<RowRegions, Watch>>,
    // Raw probes can change from an answer to a refusal even for hidden
    // rows. Keep these separate from the disclosed overlap test.
    encodings: BTreeMap<(Lane, bool), Vec<usize>>,
    unbounded: Vec<usize>,
    invalid: BTreeSet<usize>,
    accepted: BTreeSet<RowKey>,
    processed: usize,
    pub(super) checks: usize,
}

impl Wave {
    pub(super) fn watch(&mut self, item: usize, probes: &[IndexProbe]) {
        for (at, probe) in probes.iter().enumerate() {
            let Some(region) = probe.region() else {
                self.unbounded.push(item);
                continue;
            };
            if let Extent::Grid(area) = &region.extent {
                self.encodings
                    .entry((region.lane, area.quantized()))
                    .or_default()
                    .push(item);
            }
            self.pending.push(RegionEdit::Put((item, at), region));
        }
    }

    pub(super) fn conflicts(
        &mut self,
        prior: &[FieldChanges],
        reads: &FieldReads,
        base: &FieldSnapshot,
    ) -> bool {
        if !self.pending.is_empty() {
            let Ok(index) = RegionIndex::new(HeapNodeStore::new())
                .edit_batch(std::mem::take(&mut self.pending));
            self.regions = Some(index);
        }
        // A budget retry may skip a conflict check, leaving multiple
        // accepted stages to account for on the next speculative item.
        let Some(stages) = prior.get(self.processed..) else {
            return true;
        };
        self.processed = prior.len();
        for stage in stages {
            self.accepted.extend(stage.keys.iter().copied());
            for change in &stage.indexes {
                self.invalidate(change, base);
            }
        }
        // Home and disclosure reads use the committed basis. Only draft
        // dependencies can be changed by a preceding stage.
        reads.panicked
            || self.invalid.contains(&prior.len())
            || reads.rows.intersects(&self.accepted, &mut self.checks)
    }

    fn invalidate(&mut self, change: &RowCrossing, base: &FieldSnapshot) {
        for image in change.before.iter().chain(&change.after) {
            if let ImageAt::Grid(area) = &image.at
                && let Some(items) = self.encodings.remove(&(image.lane, !area.quantized()))
            {
                self.invalid.extend(items);
            }
        }
        let mut visible = None;
        let mut observable = || *visible.get_or_insert_with(|| base.observable(change));
        if !self.unbounded.is_empty() && observable() {
            self.invalid.extend(self.unbounded.drain(..));
        }
        let Some(regions) = &self.regions else { return };
        let mut retired = Vec::new();
        let Ok(visited) = regions.touched(change, |&id, region| {
            if id.0 < self.processed || self.invalid.contains(&id.0) || observable() {
                if id.0 >= self.processed {
                    self.invalid.insert(id.0);
                }
                retired.push(RegionEdit::Remove(id, region.clone()));
            }
        });
        self.checks += visited;
        if !retired.is_empty() {
            let Ok(remaining) = regions.edit_batch(retired);
            self.regions = Some(remaining);
        }
    }
}
