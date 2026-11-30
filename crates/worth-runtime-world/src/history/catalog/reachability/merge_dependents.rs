//! The merges whose second parent a commit is.
use super::{lock_slot, HistoryReachabilityIndex, HistoryReachabilityRecord};
use crate::identity::CompositeCommitIdentity;

impl HistoryReachabilityIndex {
    /// A merge of `source` was reserved. It may still be abandoned.
    pub(in crate::history::catalog) fn reserve_merge(&mut self, source: &CompositeCommitIdentity) {
        self.adjust_merges(source, |record| record.forming_merges += 1);
    }

    pub(in crate::history::catalog) fn install_forming_merge(
        &mut self,
        source: &CompositeCommitIdentity,
    ) {
        self.adjust_merges(source, |record| {
            record.forming_merges -= 1;
            record.merges += 1;
        });
    }

    pub(in crate::history::catalog) fn abandon_forming_merge(
        &mut self,
        source: &CompositeCommitIdentity,
    ) {
        self.adjust_merges(source, |record| record.forming_merges -= 1);
        self.mark_changed(source);
    }

    /// An installed merge of `source` left history.
    pub(in crate::history::catalog) fn release_merge(&mut self, source: &CompositeCommitIdentity) {
        self.adjust_merges(source, |record| record.merges -= 1);
        self.mark_changed(source);
    }

    fn adjust_merges(
        &mut self,
        source: &CompositeCommitIdentity,
        adjust: impl FnOnce(&mut HistoryReachabilityRecord),
    ) {
        let slot = self
            .records
            .get(source)
            .expect("a merge retains its second parent");
        adjust(
            lock_slot(slot)
                .as_mut()
                .expect("an installed second parent has its record"),
        );
    }
}
