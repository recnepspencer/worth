//! Rebuildable selection indexes over retained derived generations.
pub mod admitted_publication;
pub mod admitted_selection;
pub mod checkpoint_inputs;
pub mod discard;
pub mod incremental_retirement;
pub mod insertion_quote;
pub mod installation;
pub mod scope;
pub mod selection_retention;
pub mod selection_work;
pub(in crate::internal_port::runtime::state::subsystems::indexing) use admitted_selection::navigation_work;
#[cfg(test)]
pub mod tests;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use crate::branch::indexes::data::DerivedIndexGeneration;
use crate::contracts::history::data::coordinates::{BranchId, CommitId};
use crate::contracts::identity::data::primitives::VersionId;
use crate::contracts::indexes::data::definition::{DerivedIndexGenerationId, DerivedIndexId};
use crate::contracts::schema::data::SchemaVersionId;

use super::prepared_publication::CatalogArtifactVisibility;
use scope::GenerationScope;

/// Generation payloads have one owner. Selection tables carry identities only;
/// restoring a replacement removes every old binding before installing the new one.
#[derive(Debug, Clone, Default)]
pub(super) struct GenerationCatalog {
    entries: BTreeMap<DerivedIndexGenerationId, Arc<DerivedIndexGeneration>>,
    artifact_visibility: BTreeMap<DerivedIndexGenerationId, CatalogArtifactVisibility>,
    /// Published identities remain burned after reclamation; reservations stay private.
    generation_high_water: u64,
    scopes: BTreeMap<DerivedIndexId, GenerationScopes>,
    commits: BTreeMap<CommitId, BTreeSet<DerivedIndexGenerationId>>,
    versions: BTreeMap<VersionId, BTreeSet<DerivedIndexGenerationId>>,
    retirement_cursor: Option<DerivedIndexGenerationId>,
    retirement_cycle_end: Option<DerivedIndexGenerationId>,
    work: selection_work::SelectionWork,
}

#[derive(Debug, Clone, Default)]
struct GenerationScopes {
    global: GenerationScope,
    branches: BTreeMap<BranchId, GenerationScope>,
}

impl GenerationCatalog {
    pub(super) fn generation_frontier(&self) -> u64 {
        self.generation_high_water.saturating_add(1)
    }

    pub(super) fn restore_frontier(&mut self, frontier: u64) {
        self.generation_high_water = self.generation_high_water.max(frontier.saturating_sub(1));
    }

    /// Retain selectable generations at exact root bases, plus one current
    /// locator per index and publishing branch for latest-generation callers.
    /// Selection maps are rebuilt so no stale scope remains.
    pub(super) fn reclaim_except_versions(
        &mut self,
        retained: &crate::branch::history::retention::reclamation::RetainedIndexRoots,
        global_indexes: &BTreeSet<DerivedIndexId>,
        carried: &BTreeSet<DerivedIndexGenerationId>,
    ) -> usize {
        let mut live = self.retained_ids(retained, global_indexes);
        live.extend(carried);
        let removals = self
            .entries
            .keys()
            .filter(|id| !live.contains(id))
            .copied()
            .collect::<Vec<_>>();
        for id in &removals {
            let generation = self.entries.remove(id).expect(/* Proof: Selection records IDs from this same catalog under exclusive mutation; no intervening removal occurs before consuming the selected entries. */ "selected retained entry");
            self.remove_bindings(&generation);
        }
        removals.len()
    }

    pub(super) fn retained(
        &self,
        retained: &crate::branch::history::retention::reclamation::RetainedIndexRoots,
        global_indexes: &BTreeSet<DerivedIndexId>,
    ) -> Vec<Arc<DerivedIndexGeneration>> {
        let live = self.retained_ids(retained, global_indexes);
        self.entries
            .iter()
            .filter(|(id, _)| live.contains(id))
            .map(|(_, generation)| Arc::clone(generation))
            .collect()
    }

    fn retained_ids(
        &self,
        retained: &crate::branch::history::retention::reclamation::RetainedIndexRoots,
        global_indexes: &BTreeSet<DerivedIndexId>,
    ) -> BTreeSet<DerivedIndexGenerationId> {
        let global_versions = retained
            .live
            .iter()
            .map(|(_, version, schema)| (*version, *schema))
            .chain(
                retained
                    .retired
                    .iter()
                    .map(|(_, version, schema)| (*version, *schema)),
            )
            .chain(retained.historical_versions.iter().copied())
            .collect::<BTreeSet<_>>();
        self.entries
            .iter()
            .filter(|(id, generation)| {
                if self
                    .artifact_visibility
                    .get(id)
                    .is_some_and(|v| v.awaits_settlement())
                {
                    return true;
                }
                let version = generation.applicability.version_id;
                let schema = generation.applicability.schema_version;
                let basis_retained = if global_indexes.contains(&generation.index_id) {
                    global_versions.contains(&(version, schema))
                } else {
                    retained.historical_versions.contains(&(version, schema))
                        || retained.retired.contains(&(
                            generation.applicability.branch_id.clone(),
                            version,
                            schema,
                        ))
                        || retained.live.contains(&(
                            generation.applicability.branch_id.clone(),
                            version,
                            schema,
                        ))
                };
                self.selected_for_retention(
                    **id,
                    generation,
                    global_indexes.contains(&generation.index_id),
                    basis_retained,
                    retained
                        .latest_branches
                        .contains(&generation.source_branch_id),
                )
            })
            .map(|(id, _)| *id)
            .collect()
    }

    pub(super) fn note_payload_selection(&self) {
        self.work.read_payload();
    }

    pub(super) fn generation(
        &self,
        id: DerivedIndexGenerationId,
    ) -> Option<Arc<DerivedIndexGeneration>> {
        let generation = self.entries.get(&id)?;
        self.work.read_payload();
        Some(Arc::clone(generation))
    }

    pub(super) fn latest(
        &self,
        index: DerivedIndexId,
        branch: Option<&BranchId>,
    ) -> Option<Arc<DerivedIndexGeneration>> {
        self.generation(self.scope(index, branch)?.latest()?)
    }

    pub(super) fn exact(
        &self,
        index: DerivedIndexId,
        branch: Option<&BranchId>,
        version: VersionId,
        schema: SchemaVersionId,
    ) -> Option<Arc<DerivedIndexGeneration>> {
        self.generation(self.scope(index, branch)?.exact(version, schema)?)
    }

    pub(super) fn published_for_commit(
        &self,
        index: DerivedIndexId,
        branch: Option<&BranchId>,
        commit: CommitId,
        version: VersionId,
    ) -> Option<Arc<DerivedIndexGeneration>> {
        self.generation(
            self.scope(index, branch)?
                .published_for_commit(commit, version)?,
        )
    }

    /// Preserve routing precedence: published, branch, exact version, exact
    /// schema, then version and generation identity. At most one payload is read.
    pub(super) fn candidate(
        &self,
        index: DerivedIndexId,
        branch: Option<&BranchId>,
        version: VersionId,
        schema: SchemaVersionId,
    ) -> Option<Arc<DerivedIndexGeneration>> {
        let all = self.scope(index, None)?;
        let published = all.has_published();
        let selected = self
            .scope(index, branch)
            .filter(|scope| scope.has_status(published))
            .unwrap_or(all);
        self.generation(selected.candidate(published, version, schema)?)
    }

    fn scope(&self, index: DerivedIndexId, branch: Option<&BranchId>) -> Option<&GenerationScope> {
        let scopes = self.scopes.get(&index)?;
        match branch {
            Some(branch) => scopes.branches.get(branch),
            None => Some(&scopes.global),
        }
    }

    pub(super) fn for_commit(&self, commit: CommitId) -> Vec<Arc<DerivedIndexGeneration>> {
        self.commits
            .get(&commit)
            .into_iter()
            .flatten()
            .filter(|id| {
                self.artifact_visibility
                    .get(id)
                    .is_some_and(|v| v.is_visible())
            })
            .filter_map(|id| self.generation(*id))
            .collect()
    }

    pub(super) fn any_at_or_before(&self, version: VersionId) -> bool {
        self.versions
            .first_key_value()
            .is_some_and(|(first, _)| *first <= version)
    }

    /// Explicit cold inventory for checkpointing and forensic inspection.
    pub(super) fn all(&self) -> Vec<Arc<DerivedIndexGeneration>> {
        self.work.enumerate_inventory(self.entries.len());
        let mut generations = self
            .entries
            .iter()
            .filter(|(id, _)| {
                self.artifact_visibility
                    .get(id)
                    .is_some_and(|v| v.is_visible())
            })
            .map(|(_, generation)| Arc::clone(generation))
            .collect::<Vec<_>>();
        generations.sort_by_key(|generation| (generation.index_id, generation.generation_id));
        generations
    }

    pub(super) fn selection_counters(
        &self,
    ) -> crate::contracts::indexes::data::generation_selection_counters::DerivedIndexSelectionCounters
    {
        self.work.snapshot()
    }
}

fn remove_member<K: Ord>(
    map: &mut BTreeMap<K, BTreeSet<DerivedIndexGenerationId>>,
    key: &K,
    id: DerivedIndexGenerationId,
) {
    if let Some(ids) = map.get_mut(key) {
        ids.remove(&id);
        if ids.is_empty() {
            map.remove(key);
        }
    }
}
