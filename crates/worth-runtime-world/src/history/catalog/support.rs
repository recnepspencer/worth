use std::sync::{Arc, Mutex, MutexGuard};

use crate::identity::{CompositeCommitIdentity, RuntimeWorldOwnerIdentity};

#[cfg(test)]
use super::super::reclamation::HistoryReclamationDenial;
use super::counters::lock_counters;
use super::denial::CompositeHistoryCatalogDenial;
use super::entry::CompositeHistoryCatalogEntry;
use super::reachability::lock_index;
use super::{CompositeCommitParent, CompositeHistoryCatalogState, CompositeRuntimeWorldCommit};
use crate::history::CompositeCommitAncestry;

pub(super) fn lock_state(
    state: &Arc<Mutex<CompositeHistoryCatalogState>>,
) -> MutexGuard<'_, CompositeHistoryCatalogState> {
    state
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub(super) fn validate_owner(
    state: &CompositeHistoryCatalogState,
    actual: RuntimeWorldOwnerIdentity,
) -> Result<(), CompositeHistoryCatalogDenial> {
    lock_counters(&state.counters).record_owner_validation();
    if actual == state.owner {
        Ok(())
    } else {
        Err(CompositeHistoryCatalogDenial::ForeignOwner {
            expected: state.owner,
            actual,
        })
    }
}

pub(super) fn validate_parent_for_reservation(
    state: &mut CompositeHistoryCatalogState,
    parent: &CompositeCommitParent,
) -> Result<(), CompositeHistoryCatalogDenial> {
    lock_counters(&state.counters).record_parent_validation();
    for parent in [parent.mainline(), parent.merged_source()]
        .into_iter()
        .flatten()
    {
        validate_retained(state, parent)?;
    }
    Ok(())
}

/// Every commit an ancestry keeps has to be here to be kept.
pub(super) fn validate_kept_commits(
    state: &CompositeHistoryCatalogState,
    ancestry: &CompositeCommitAncestry,
) -> Result<(), CompositeHistoryCatalogDenial> {
    ancestry
        .kept()
        .try_for_each(|kept| validate_retained(state, kept))
}

fn validate_retained(
    state: &CompositeHistoryCatalogState,
    parent: &CompositeCommitIdentity,
) -> Result<(), CompositeHistoryCatalogDenial> {
    if parent.owner_identity() != state.owner {
        return Err(CompositeHistoryCatalogDenial::ForeignParent {
            expected: state.owner,
            actual: parent.owner_identity(),
        });
    }
    if !is_retained(state, parent) {
        return Err(CompositeHistoryCatalogDenial::MissingParent(parent.clone()));
    }
    Ok(())
}

/// Installed, and not already fenced for retirement.
pub(super) fn is_retained(
    state: &CompositeHistoryCatalogState,
    commit: &CompositeCommitIdentity,
) -> bool {
    !state.retiring.contains(commit)
        && state
            .entries
            .get(commit)
            .is_some_and(|slot| slot.get().is_some())
}

/// The parents of a commit about to be reserved and the generation they give
/// it. Both are already validated and stay installed under the same lock.
pub(super) fn ancestry_of(
    state: &CompositeHistoryCatalogState,
    parent: CompositeCommitParent,
) -> Result<CompositeCommitAncestry, CompositeHistoryCatalogDenial> {
    let generation_of = |commit: &CompositeCommitIdentity| {
        state
            .entries
            .get(commit)
            .and_then(|slot| slot.get())
            .expect("a validated parent is installed")
            .commit()
            .generation()
    };
    match parent {
        CompositeCommitParent::Root => Some(CompositeCommitAncestry::root()),
        CompositeCommitParent::Ordinary(parent) => CompositeCommitAncestry::ordinary(
            parent.commit().clone(),
            generation_of(parent.commit()),
        ),
        CompositeCommitParent::Merge(parents) => {
            let mainline = generation_of(parents.mainline());
            let source = generation_of(parents.source());
            CompositeCommitAncestry::merge(parents, mainline, source)
        }
    }
    .ok_or(CompositeHistoryCatalogDenial::ArithmeticOverflow)
}

pub(super) fn release_reservation(
    state: &mut CompositeHistoryCatalogState,
    identity: &CompositeCommitIdentity,
) {
    let Some(reservation) = state.reservations.remove(identity) else {
        return;
    };
    assert!(state
        .entries
        .remove(identity)
        .is_some_and(|slot| slot.get().is_none()));
    assert!(state.inspection_order.remove(identity));
    assert!(state.by_ordinal.remove(&identity.ordinal()).is_some());
    state.publication_revision.advance();
    lock_index(&state.reachability).release_reservation(identity);
    state.metadata.release_reservation(&reservation);
    lock_counters(&state.counters).record_metadata_release();
    let parent = reservation.ancestry.parent();
    if let Some(mainline) = parent.mainline() {
        lock_index(&state.reachability).abandon_forming_child(mainline);
    }
    for kept in reservation.ancestry.kept() {
        lock_index(&state.reachability).abandon_forming_keeper(kept);
    }
    if matches!(parent, CompositeCommitParent::Root) {
        state.root_reserved = false;
    }
}

#[cfg(test)]
pub(super) fn prevalidate_candidate_prefix(
    state: &mut CompositeHistoryCatalogState,
    candidates: &[CompositeCommitIdentity],
) -> Result<(), HistoryReclamationDenial> {
    for candidate in candidates {
        lock_counters(&state.counters).record_candidate_validation();
        if candidate.owner_identity() != state.owner {
            return Err(HistoryReclamationDenial::ForeignCandidate {
                expected: state.owner,
                actual: candidate.owner_identity(),
            });
        }
    }
    for (index, candidate) in candidates.iter().enumerate() {
        if candidates[..index].iter().any(|prior| prior == candidate) {
            return Err(HistoryReclamationDenial::DuplicateCandidate(
                candidate.clone(),
            ));
        }
    }
    for candidate in candidates {
        if state
            .entries
            .get(candidate)
            .is_none_or(|slot| slot.get().is_none())
        {
            return Err(HistoryReclamationDenial::UnknownCandidate(
                candidate.clone(),
            ));
        }
    }
    Ok(())
}

pub(super) fn remove_installed(
    state: &mut CompositeHistoryCatalogState,
    identity: &CompositeCommitIdentity,
) -> Arc<std::sync::OnceLock<CompositeHistoryCatalogEntry>> {
    let (entry, parent) = detach_installed(state, identity);
    // The base's parent was retired before it; nothing remains to release.
    if let Some((parent, _)) = parent
        && state.entries.contains_key(&parent)
    {
        lock_index(&state.reachability).decrement_descendant_dependency(&parent);
    }
    entry
}

/// Removes one installed commit whose reachability row is already released,
/// and returns its effective parent. The parent's dependency is left for the
/// caller: reclamation releases it, and retirement hands it to the child.
pub(super) fn detach_installed(
    state: &mut CompositeHistoryCatalogState,
    identity: &CompositeCommitIdentity,
) -> (
    Arc<std::sync::OnceLock<CompositeHistoryCatalogEntry>>,
    Option<(CompositeCommitIdentity, usize)>,
) {
    let entry = state
        .entries
        .remove(identity)
        .expect("prevalidated candidate remains installed during reclamation");
    assert!(state.inspection_order.remove(identity));
    assert!(state.by_ordinal.remove(&identity.ordinal()).is_some());
    state
        .externally_retained_ordinals
        .remove(&identity.ordinal());
    state.publication_revision.advance();
    let installed = entry.get().expect("prevalidated installed slot");
    let parent = effective_parent(state, installed.commit());
    state.spliced.remove(identity);
    state.unkept_commits.remove(identity);
    state.patching.remove(&identity.ordinal());
    lock_index(&state.reachability).remove_installed(identity);
    for kept in installed.commit().ancestry().kept() {
        if state.entries.contains_key(kept) {
            // A removed commit no longer keeps what it merged or patched. The
            // next release walk continues from there, as it does from the
            // mainline.
            lock_index(&state.reachability).release_keeper(kept);
            state.unkept_commits.insert(*kept);
        }
    }
    state
        .metadata
        .release_installed(installed.metadata_charge());
    lock_counters(&state.counters).record_metadata_release();
    if state.root.as_ref() == Some(identity) {
        state.root = None;
    }
    (entry, parent)
}

/// The parent `commit` depends on and the original generations between them.
/// Retirement may have spliced commits out of that edge.
pub(super) fn effective_parent(
    state: &CompositeHistoryCatalogState,
    commit: &CompositeRuntimeWorldCommit,
) -> Option<(CompositeCommitIdentity, usize)> {
    match state.spliced.get(commit.identity()) {
        Some(spliced) => Some((spliced.parent.clone(), spliced.generations)),
        None => commit.parent().mainline().map(|parent| (parent.clone(), 1)),
    }
}
