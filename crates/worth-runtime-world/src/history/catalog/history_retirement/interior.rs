//! Eligibility and the single effect path for retiring an installed interior.
use super::super::support::{detach_installed, effective_parent};
use super::super::{lock_index, CompositeHistoryCatalogState};
use super::{installed, SplicedParent};
use crate::identity::CompositeCommitIdentity;

/// Assessed while the caller holds the catalog lock; construction is private
/// to the entry owner, and application consumes the exact selected child/span.
pub(super) struct EligibleInterior {
    commit: CompositeCommitIdentity,
    child: CompositeCommitIdentity,
    child_span: usize,
    parent: Option<(CompositeCommitIdentity, usize)>,
}

impl EligibleInterior {
    /// [`Self::assess`] keeping the commits a head or an undone tip may still
    /// undo or redo to. Every new retirement is selected this way; only an
    /// acknowledged durable retirement, already chosen, applies without it.
    pub(super) fn assess_outside_undo(
        state: &CompositeHistoryCatalogState,
        commit: &CompositeCommitIdentity,
    ) -> Option<Self> {
        Self::assess(state, commit)
            .filter(|eligible| !super::undo_window::within(state, &eligible.child))
    }

    pub(super) fn assess(
        state: &CompositeHistoryCatalogState,
        commit: &CompositeCommitIdentity,
    ) -> Option<Self> {
        if state
            .externally_retained_ordinals
            .contains(&commit.ordinal())
        {
            return None;
        }
        let entry = installed(state, commit)?;
        if entry
            .publication
            .as_ref()
            .is_some_and(|publication| publication.awaits_delivery())
        {
            return None;
        }
        // Splicing out a merge would drop its second parent edge, and splicing
        // out a pick or a revert what it did.
        if entry.commit().ancestry().takes_no_fold() {
            return None;
        }
        let record = lock_index(&state.reachability)
            .lookup(commit)
            .expect("an installed commit has its reachability record");
        if record.direct_protections() != 0 || record.is_kept() {
            return None;
        }
        let child = record.sole_installed_child()?.clone();
        let child_entry = installed(state, &child).expect("a reverse child is installed");
        // A merge and a pick author no change of their own, so they cannot take
        // a commit's in. A revert's change is exactly what it compensates.
        if child_entry.commit().ancestry().takes_no_fold() {
            return None;
        }
        let (selected_parent, child_span) = effective_parent(state, child_entry.commit())
            .expect("an installed child has its effective parent");
        assert_eq!(
            &selected_parent, commit,
            "reverse and canonical effective edges agree"
        );
        let parent = effective_parent(state, entry.commit())
            .filter(|(parent, _)| installed(state, parent).is_some());
        Some(Self {
            commit: commit.clone(),
            child,
            child_span,
            parent,
        })
    }

    pub(super) fn child(&self) -> &CompositeCommitIdentity {
        &self.child
    }

    pub(super) fn retire(
        self,
        state: &mut CompositeHistoryCatalogState,
    ) -> std::sync::Arc<std::sync::OnceLock<super::super::CompositeHistoryCatalogEntry>> {
        lock_index(&state.reachability).transfer_sole_child(&self.commit, &self.child);
        let (entry, _) = detach_installed(state, &self.commit);
        match self.parent {
            Some((parent, span)) => {
                state.spliced.insert(
                    self.child,
                    SplicedParent {
                        parent,
                        generations: self.child_span.saturating_add(span),
                    },
                );
            }
            None => {
                state.spliced.remove(&self.child);
                state.root = Some(self.child);
            }
        }
        entry
    }
}
