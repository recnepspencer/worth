//! Held-name resolution over a proposal's pending and retained names.

use super::invariant_group_names::PendingGroupNames;
use super::name_observation_view::PersistentNameObservationView;
use super::name_resolution::{committed_state, resolve_selected, LiveCandidate, PathState};
use crate::contracts::history::data::coordinates::CommitId;
use crate::contracts::lineage::data::name_resolution::{
    InvariantNameTarget, PersistentNameKey, PersistentNameResolutionOutcome,
    PersistentNameSelection,
};
use crate::contracts::lineage::data::LineageRecordTarget;
use crate::lineage::authority::PendingCommitNames;

/// Resolve at the actual proposed commit, with unallocated record lineages
/// represented by their authorized record coordinates. The forward walk is
/// the same one used for a retained observation.
pub fn resolve_invariant_name<E>(
    committed: Option<PersistentNameObservationView<'_>>,
    proposed: Option<(CommitId, &PendingCommitNames, Option<&PendingGroupNames>)>,
    held: PersistentNameKey,
    selection: &PersistentNameSelection,
    admit: &mut dyn FnMut(u64, u64) -> Result<(), E>,
) -> Result<PersistentNameResolutionOutcome<InvariantNameTarget>, E> {
    let committed_basis = committed.map(|view| view.basis());
    let basis = proposed
        .map(|(commit, _, _)| commit)
        .or(committed_basis)
        .unwrap_or(CommitId(0));
    let retention_floor = committed.and_then(|view| view.index?.retention_floor());
    // A proposed commit cannot make its pruned retained basis readable.
    if let (Some(committed), Some(floor)) = (committed_basis, retention_floor)
        && committed < floor
    {
        return resolve_selected(held, selection, committed, retention_floor, admit, |_| None);
    }
    resolve_selected(held, selection, basis, retention_floor, admit, |key| {
        if let Some((commit, pending, groups)) = proposed {
            if let PersistentNameKey::Group(group) = key
                && let Some(state) = groups.and_then(|groups| groups.state(*group, commit))
            {
                return Some(state);
            }
            if let Some(record) = pending.rebound_record(*key) {
                let target = match (*key, record) {
                    (PersistentNameKey::Entity(name), LineageRecordTarget::Entity(entity)) => {
                        InvariantNameTarget::Entity { name, entity }
                    }
                    (
                        PersistentNameKey::Relation(name),
                        LineageRecordTarget::Relation(relation),
                    ) => InvariantNameTarget::Relation { name, relation },
                    _ => return None,
                };
                let birth = pending
                    .birth_of(*key)
                    .map(|birth| birth.parts())
                    .or_else(|| committed?.birth_of(*key));
                return Some(PathState::Live(LiveCandidate {
                    target,
                    carriers: None,
                    side: birth
                        .map(|birth| birth.canonical_discriminator())
                        .filter(|side| !side.is_empty()),
                }));
            }
            if let Some(ending) = pending.ending(*key) {
                return Some(PathState::Ended {
                    since: commit,
                    lineage: Some(ending.lineage),
                    edges: &ending.successors,
                });
            }
        }
        let view = committed?;
        committed_state(
            view.index?.entry_in(key, view.scope)?,
            view.basis(),
            Into::into,
        )
    })
}
