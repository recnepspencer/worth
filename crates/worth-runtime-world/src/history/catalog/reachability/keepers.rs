//! The commits that keep another beside their mainline retained and unfolded.
use super::{lock_slot, HistoryReachabilityIndex, HistoryReachabilityRecord};
use crate::identity::CompositeCommitIdentity;

impl HistoryReachabilityIndex {
    /// A keeper of `kept` was reserved. It may still be abandoned.
    pub(in crate::history::catalog) fn reserve_keeper(&mut self, kept: &CompositeCommitIdentity) {
        self.adjust_keepers(kept, |record| record.forming_keepers += 1);
    }

    pub(in crate::history::catalog) fn install_forming_keeper(
        &mut self,
        kept: &CompositeCommitIdentity,
    ) {
        self.adjust_keepers(kept, |record| {
            record.forming_keepers -= 1;
            record.keepers += 1;
        });
    }

    pub(in crate::history::catalog) fn abandon_forming_keeper(
        &mut self,
        kept: &CompositeCommitIdentity,
    ) {
        self.adjust_keepers(kept, |record| record.forming_keepers -= 1);
        self.mark_changed(kept);
    }

    /// An installed keeper of `kept` left history.
    pub(in crate::history::catalog) fn release_keeper(&mut self, kept: &CompositeCommitIdentity) {
        self.adjust_keepers(kept, |record| record.keepers -= 1);
        self.mark_changed(kept);
    }

    fn adjust_keepers(
        &mut self,
        kept: &CompositeCommitIdentity,
        adjust: impl FnOnce(&mut HistoryReachabilityRecord),
    ) {
        let slot = self
            .records
            .get(kept)
            .expect("a keeper retains what it keeps");
        adjust(
            lock_slot(slot)
                .as_mut()
                .expect("a kept commit has its record"),
        );
    }
}
