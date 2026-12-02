//! Retirement of the unprotected history behind a live commit.
//!
//! History is single-rooted. Retirement walks the kept commit's first-parent
//! ancestry and removes each commit that nothing needs. A commit is needed while
//! it holds a direct protection, a second child or reservation, or performed
//! facts whose delivery is still unconsumed. A merge and both its parents are
//! needed: the second parent's edge is one no splice can carry, and a merge
//! authors no change of its own, so it cannot take its mainline's in. A commit
//! that picks or reverts another is needed for the same reasons, with its mainline
//! and both ends of the edge it names. Every commit with two children or two
//! parents therefore stays, so a merge base found over what is retained is the
//! merge base of the whole history. A retired base hands
//! the root to its kept child. A retired interior commit is spliced out: its kept
//! child now depends on the retired commit's parent and records how many
//! generations the edge spans. A fork point and every protected commit stay, so a
//! long-lived sibling or an old held read keeps only itself, never the history
//! between it and the head. The one exception is a head's own undo window: the
//! last commits of a contract's undo window on the first-parent line below a live head or an
//! undone tip stay, so personal undo can return to them.

use std::sync::{Arc, OnceLock};

use crate::identity::CompositeCommitIdentity;

use super::support::{effective_parent, lock_state, remove_installed, validate_owner};
use super::{lock_index, CompositeHistoryCatalog, CompositeHistoryCatalogDenial};
use super::{CompositeHistoryCatalogEntry, CompositeHistoryCatalogState};
mod durable;
pub(crate) use durable::PendingDurableHistoryRetirement;
mod interior;
use interior::EligibleInterior;
mod undo_window;
pub(super) use undo_window::installed_undo_window;

/// Entries removed from the catalog. Dropping them releases their component
/// pins, so the caller drops them only after the catalog lock is gone.
pub(crate) type RetiredHistoryEntries = Vec<Arc<OnceLock<CompositeHistoryCatalogEntry>>>;

/// The installed parent a kept commit depends on after retirement spliced
/// out the commits between them, and the original generations the edge spans.
#[derive(Debug, Clone)]
pub(super) struct SplicedParent {
    pub(super) parent: CompositeCommitIdentity,
    pub(super) generations: usize,
}

impl CompositeHistoryCatalog {
    /// Records World commit ordinals held by external durable subsystems (e.g.
    /// active correction material) so interior retirement skips them in O(1)
    /// without keeping them in the dirty frontier. Commits already fenced in
    /// `state.retiring` are skipped so durable retirement settlement cannot be
    /// invalidated mid-publication.
    pub(crate) fn retain_external_history_ordinals(&self, ordinals: &[u64]) {
        if ordinals.is_empty() {
            return;
        }
        let mut state = lock_state(&self.state);
        for &ordinal in ordinals {
            if state
                .by_ordinal
                .get(&ordinal)
                .is_some_and(|commit| state.retiring.contains(commit))
            {
                continue;
            }
            state.externally_retained_ordinals.insert(ordinal);
        }
    }

    /// Releases externally retained World commit ordinals and marks any still-
    /// installed, non-retiring commits dirty so a later retirement pass
    /// reclaims them.
    pub(crate) fn release_external_history_ordinals(&self, ordinals: &[u64]) {
        if ordinals.is_empty() {
            return;
        }
        let mut state = lock_state(&self.state);
        for &ordinal in ordinals {
            if state.externally_retained_ordinals.remove(&ordinal)
                && let Some(commit) = state.by_ordinal.get(&ordinal).cloned()
                && !state.retiring.contains(&commit)
                && installed(&state, &commit).is_some()
            {
                lock_index(&state.reachability).mark_changed(&commit);
            }
        }
    }

    /// Automatic owner-wide retirement visits only changed reachability slots.
    /// Returned payloads must be dropped after releasing the catalog lock.
    pub(crate) fn retire_changed_history(&self, preserve_undo: bool) -> RetiredHistoryEntries {
        let mut state = lock_state(&self.state);
        let mut retired = Vec::new();
        loop {
            let next = lock_index(&state.reachability).pop_changed();
            let Some(commit) = next else {
                break;
            };
            let left = preserve_undo
                .then(|| undo_window::leaving(&state, &commit))
                .flatten();
            for commit in std::iter::once(commit).chain(left) {
                if let Some(eligible) =
                    EligibleInterior::assess_changed(&state, &commit, preserve_undo)
                {
                    retired.push(eligible.retire(&mut state));
                }
            }
        }
        retired
    }

    /// Retires every unprotected commit on `keep`'s ancestry, oldest first.
    pub(crate) fn retire_unprotected_history(
        &self,
        keep: &CompositeCommitIdentity,
    ) -> Result<RetiredHistoryEntries, CompositeHistoryCatalogDenial> {
        let mut state = lock_state(&self.state);
        validate_owner(&state, keep.owner_identity())?;
        let ancestry = installed_ancestry(&state, keep)?;
        let mut retired = Vec::new();
        let mut child = keep.clone();
        for commit in &ancestry {
            let Some(eligible) = EligibleInterior::assess_changed(&state, commit, false) else {
                child = commit.clone();
                continue;
            };
            assert_eq!(
                eligible.child(),
                &child,
                "the assessed child is on the selected ancestry"
            );
            retired.push(eligible.retire(&mut state));
        }
        retired.reverse();
        Ok(retired)
    }

    /// Releases the history a closed branch alone needed, walking from
    /// `from` toward the root. Each commit with no protection and no
    /// descendant is removed, which ends its parent's dependency on it, so
    /// the walk continues past the branch's fork point into inherited
    /// history no live branch reaches any more. It stops at the first
    /// commit something still needs: a head a live product reference carries
    /// or an installed descendant owns that commit and everything behind it,
    /// so the release is complete; a held read, receipt, forming child,
    /// unconsumed delivery or a head still in publication or creation custody
    /// owns nothing behind it, so the walk reports it as the commit to resume
    /// from. A `from` already removed has nothing left to release. Whoever
    /// later removes an owning descendant walks on from it the same way.
    pub(crate) fn release_retired_branch_history(
        &self,
        from: &CompositeCommitIdentity,
    ) -> Result<
        (RetiredHistoryEntries, Option<CompositeCommitIdentity>),
        CompositeHistoryCatalogDenial,
    > {
        let mut state = lock_state(&self.state);
        validate_owner(&state, from.owner_identity())?;
        let mut released = Vec::new();
        let held = release_from(&mut state, from, &mut released);
        // What a removed commit kept is released the same way. One still held
        // waits for a later walk.
        let mut waiting = Vec::new();
        while let Some(source) = state.unkept_commits.pop_first() {
            waiting.extend(release_from(&mut state, &source, &mut released));
        }
        state.unkept_commits.extend(waiting);
        Ok((released, held))
    }

    /// The commits of `candidates` still installed, in their given order.
    pub(crate) fn retained_commits(
        &self,
        candidates: &[CompositeCommitIdentity],
    ) -> Vec<CompositeCommitIdentity> {
        let state = lock_state(&self.state);
        candidates
            .iter()
            .filter(|commit| installed(&state, commit).is_some())
            .cloned()
            .collect()
    }
}

/// Remove `from` and what only it needed, toward the root. Returns the commit
/// something that owns no ancestry still holds.
fn release_from(
    state: &mut CompositeHistoryCatalogState,
    from: &CompositeCommitIdentity,
    released: &mut RetiredHistoryEntries,
) -> Option<CompositeCommitIdentity> {
    let mut next = Some(from.clone());
    while let Some(commit) = next.take() {
        let entry = installed(state, &commit)?;
        match retired_branch_need(state, &commit) {
            RetiredBranchNeed::Owned => return None,
            RetiredBranchNeed::Held => return Some(commit),
            RetiredBranchNeed::Unneeded => {}
        }
        next = effective_parent(state, entry.commit()).map(|(parent, _)| parent);
        released.push(remove_installed(state, &commit));
    }
    None
}

enum RetiredBranchNeed {
    Unneeded,
    /// A live product head or a descendant owns this commit's ancestry.
    Owned,
    /// Something that owns no ancestry still needs this commit.
    Held,
}

fn retired_branch_need(
    state: &CompositeHistoryCatalogState,
    commit: &CompositeCommitIdentity,
) -> RetiredBranchNeed {
    let reachability = lock_index(&state.reachability)
        .lookup(commit)
        .expect("an installed commit has a reachability row");
    // A head a live product reference carries owns its ancestry whatever
    // else is forming on it; one still in custody is only held.
    if reachability.held_by_product_head() {
        return RetiredBranchNeed::Owned;
    }
    if reachability.descendant_dependencies() > 0 {
        // A child still forming may be abandoned, leaving this commit with
        // no descendant; only an installed child owns the ancestry.
        return if reachability.has_forming_child() {
            RetiredBranchNeed::Held
        } else {
            RetiredBranchNeed::Owned
        };
    }
    if reachability.installed_keepers() > 0 {
        return RetiredBranchNeed::Owned;
    }
    if reachability.has_forming_keeper() {
        return RetiredBranchNeed::Held;
    }
    let awaits_delivery = installed(state, commit)
        .and_then(|entry| entry.publication.as_ref())
        .is_some_and(|publication| publication.awaits_delivery());
    if awaits_delivery || reachability.direct_protections() > 0 {
        RetiredBranchNeed::Held
    } else {
        RetiredBranchNeed::Unneeded
    }
}

/// Installed ancestors of `keep`, newest first. The walk ends at the root or
/// at the base whose parent was already retired.
fn installed_ancestry(
    state: &CompositeHistoryCatalogState,
    keep: &CompositeCommitIdentity,
) -> Result<Vec<CompositeCommitIdentity>, CompositeHistoryCatalogDenial> {
    let mut entry = installed(state, keep)
        .ok_or_else(|| CompositeHistoryCatalogDenial::UnknownProtectionTarget(keep.clone()))?;
    let mut ancestry = Vec::new();
    while let Some((parent, _)) = effective_parent(state, entry.commit()) {
        let Some(parent_entry) = installed(state, &parent) else {
            break;
        };
        ancestry.push(parent);
        entry = parent_entry;
    }
    Ok(ancestry)
}

fn installed<'state>(
    state: &'state CompositeHistoryCatalogState,
    identity: &CompositeCommitIdentity,
) -> Option<&'state CompositeHistoryCatalogEntry> {
    state.entries.get(identity).and_then(|slot| slot.get())
}
