//! Only actual changed support and its complete final ancestor closure is requalified.
use super::*;

impl SourceTree {
    pub fn affected(
        &self,
        before: &SourceTree,
        changes: &[Change],
        edits: &[Edit],
        mut affected: Map<usize, ()>,
        execution: &ExecutionRequest<'_, '_>,
        control: &Control<'_>,
    ) -> Result<Map<usize, ()>, Stop> {
        // Every live seed schedules its own final parent. Another seed may
        // stop this walk before its turn because that turn still closes its
        // parent chain; seed membership alone is not a completed closure.
        for edit in edits {
            if edit.region.is_some()
                && let Some(parent) = self.parent(edit.ordinal, control)?
            {
                self.add_ancestors(parent, &mut affected, execution, control)?;
            }
        }
        for change in changes {
            for (tree, slot) in [(before, change.before), (self, change.after)] {
                if let Some(slot) = slot {
                    maps::lookup(control, tree.sources.len(), size_of::<Slot>())?;
                    if let Some(node) = tree.sources.get(&slot).copied() {
                        self.add_ancestors(node, &mut affected, execution, control)?;
                    }
                }
            }
        }
        Ok(affected)
    }
    fn add_ancestors(
        &self,
        ordinal: usize,
        affected: &mut Map<usize, ()>,
        execution: &ExecutionRequest<'_, '_>,
        control: &Control<'_>,
    ) -> Result<(), Stop> {
        if self.region_at(ordinal, control)?.is_none() {
            return Ok(());
        }
        let mut current = Some(ordinal);
        while let Some(node) = current {
            maps::lookup(control, affected.len(), size_of::<usize>())?;
            if affected.contains_key(&node) {
                break;
            }
            maps::insert(affected, &node, &(), execution, control)?;
            current = self.parent(node, control)?;
        }
        Ok(())
    }
}
