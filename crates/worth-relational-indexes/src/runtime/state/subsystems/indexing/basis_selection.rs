//! Exact-root applicability carries persistent selections.
pub mod admission;
pub mod checkpoint;
pub mod cold_merge;
pub mod empty_basis;
pub mod frozen_checkpoint;
mod navigation;
pub mod payment;
use super::{IndexingState, IndexingSubsystem};
use crate::contracts::history::data::coordinates::{BranchId, CommitId};
use crate::contracts::identity::data::primitives::VersionId;
use crate::contracts::indexes::data::definition::DerivedIndexId;
use crate::contracts::indexes::data::maintenance::DerivedIndexMaintenanceDenialKind as Denial;
use crate::contracts::schema::data::SchemaVersionId;
pub(super) use frozen_checkpoint::{FrozenBasisSelections, OriginalCheckpointBases};
use std::sync::Arc;
use worth_foundational::{DagDirtyLinks, DagDirtyList};
use worth_relational_branch::internal_port::indexes::data::DerivedIndexGeneration;

type Key = (Option<Arc<BranchId>>, VersionId);
type Selections = im::OrdMap<DerivedIndexId, Arc<DerivedIndexGeneration>>;

#[derive(Clone, Debug)]
pub struct PreparedIndexBasisSelection {
    pub(crate) branch: BranchId,
    pub(crate) commit: CommitId,
    pub(crate) version: VersionId,
    pub(crate) schema: SchemaVersionId,
    state: Arc<super::IndexSelectionState>,
    globals: im::OrdSet<DerivedIndexId>,
}

#[derive(Clone, Debug, Default)]
pub(super) struct BasisSelections {
    entries: std::collections::BTreeMap<Key, BasisSelectionEntry>,
    retirement: DagDirtyList<Key>,
    versions: std::collections::BTreeMap<VersionId, VersionSelections>,
}
#[derive(Clone, Debug)]
struct BasisSelectionEntry {
    basis: Arc<PreparedIndexBasisSelection>,
    retirement: DagDirtyLinks<Key>,
}
#[derive(Clone, Debug, Default)]
struct VersionSelections {
    global: Option<Arc<PreparedIndexBasisSelection>>,
    branches: std::collections::BTreeMap<Arc<BranchId>, Arc<PreparedIndexBasisSelection>>,
}
impl BasisSelections {
    pub(super) fn get(
        &self,
        branch: Option<&BranchId>,
        version: VersionId,
    ) -> Option<&Arc<PreparedIndexBasisSelection>> {
        let version = self.versions.get(&version)?;
        match branch {
            Some(branch) => version.branches.get(branch),
            None => version.global.as_ref(),
        }
    }
    pub(super) fn install(&mut self, basis: PreparedIndexBasisSelection) {
        let version = basis.version;
        let branch = basis.branch.clone();
        if !basis.state.global.is_empty() {
            let mut global = basis.clone();
            global.state = Arc::new(super::IndexSelectionState {
                exact: basis.state.global.clone(),
                global: basis.state.global.clone(),
            });
            self.replace_lookup((None, version), Some(Arc::new(global)));
        }
        let basis = Arc::new(basis);
        self.replace_lookup((Some(Arc::new(branch)), version), Some(basis));
    }
    pub(super) fn insert_generation(
        &mut self,
        generation: Arc<DerivedIndexGeneration>,
        globals: &im::OrdSet<DerivedIndexId>,
    ) {
        let mut basis = self
            .get(
                Some(&generation.source_branch_id),
                generation.applicability.version_id,
            )
            .map(|basis| basis.as_ref().clone())
            .unwrap_or_else(|| PreparedIndexBasisSelection {
                branch: generation.source_branch_id.clone(),
                commit: generation.source_commit_id,
                version: generation.applicability.version_id,
                schema: generation.applicability.schema_version,
                state: Arc::new(super::IndexSelectionState::default()),
                globals: globals.clone(),
            });
        basis.globals = globals.clone();
        basis.replace(generation);
        self.install(basis);
    }
    /// Cost: explicit derived-state discard visits its retained basis selections.
    pub(super) fn discard(&mut self, index: DerivedIndexId) {
        let changed: Vec<_> = self
            .entries
            .iter()
            .filter(|(_, entry)| entry.basis.state.exact.contains(&index))
            .map(|(key, entry)| (key.clone(), entry.basis.as_ref().clone()))
            .collect();
        for (key, mut basis) in changed {
            let state = Arc::make_mut(&mut basis.state);
            state.remove(&index);
            if state.exact.is_empty() {
                self.replace_lookup(key, None);
            } else {
                self.replace_lookup(key, Some(Arc::new(basis)));
            }
        }
    }
    /// Cost: a fixed retirement quota; the history owner decides actual custody.
    pub(super) fn retire(
        &mut self,
        maximum: usize,
        mut held: impl FnMut(Option<&BranchId>, VersionId, SchemaVersionId) -> bool,
    ) {
        let visits = maximum.min(self.retirement.len());
        for _ in 0..visits {
            let key = self.retirement.head().expect("bounded retirement visit");
            let basis = &self.entries[&key].basis;
            // Global selections follow any branch or historical holder of
            // the version. Held rows rotate without allocating new links.
            if held(key.0.as_deref(), basis.version, basis.schema) {
                self.unlink_retirement(&key);
                self.enqueue_retirement(key);
            } else {
                self.replace_lookup(key, None);
            }
        }
    }

    fn enqueue_retirement(&mut self, key: Key) {
        let mut links = std::mem::take(
            &mut self
                .entries
                .get_mut(&key)
                .expect("installed retirement row")
                .retirement,
        );
        self.retirement
            .mark(key.clone(), &mut links, |neighbor, edit| {
                self.entries
                    .get_mut(&neighbor)
                    .expect("linked retirement neighbor")
                    .retirement
                    .apply(edit);
            });
        self.entries
            .get_mut(&key)
            .expect("installed retirement row")
            .retirement = links;
    }

    fn unlink_retirement(&mut self, key: &Key) {
        let mut links = std::mem::take(
            &mut self
                .entries
                .get_mut(key)
                .expect("installed retirement row")
                .retirement,
        );
        self.retirement.forget(&mut links, |neighbor, edit| {
            self.entries
                .get_mut(&neighbor)
                .expect("linked retirement neighbor")
                .retirement
                .apply(edit);
        });
    }
    /// cost-lane: explicit reclamation scans the retained exact-basis catalog.
    pub(super) fn reclaim(
        &mut self,
        retained: &worth_relational_branch::internal_port::history::retention::reclamation::RetainedIndexRoots,
    ) {
        let retained_global: std::collections::BTreeSet<_> = retained
            .historical_versions
            .iter()
            .copied()
            .chain(
                retained
                    .live
                    .iter()
                    .chain(&retained.retired)
                    .map(|(_, version, schema)| (*version, *schema)),
            )
            .collect();
        let removed: Vec<_> = self
            .entries
            .iter()
            .filter(|(key, entry)| !match &key.0 {
                None => retained_global.contains(&(entry.basis.version, entry.basis.schema)),
                Some(branch) => {
                    retained
                        .historical_versions
                        .contains(&(entry.basis.version, entry.basis.schema))
                        || retained.live.contains(&(
                            branch.as_ref().clone(),
                            entry.basis.version,
                            entry.basis.schema,
                        ))
                        || retained.retired.contains(&(
                            branch.as_ref().clone(),
                            entry.basis.version,
                            entry.basis.schema,
                        ))
                }
            })
            .map(|(key, ..)| key.clone())
            .collect();
        for key in removed {
            self.replace_lookup(key, None);
        }
    }
    fn replace_lookup(&mut self, key: Key, basis: Option<Arc<PreparedIndexBasisSelection>>) {
        use std::collections::btree_map::Entry;
        match basis {
            Some(basis) => match self.entries.entry(key.clone()) {
                Entry::Occupied(mut entry) => entry.get_mut().basis = basis,
                Entry::Vacant(entry) => {
                    entry.insert(BasisSelectionEntry {
                        basis,
                        retirement: DagDirtyLinks::default(),
                    });
                    self.enqueue_retirement(key.clone());
                }
            },
            None => {
                self.unlink_retirement(&key);
                self.entries.remove(&key);
            }
        }
        let basis = self.entries.get(&key).map(|entry| &entry.basis);
        let version = self.versions.entry(key.1).or_default();
        match &key.0 {
            None => version.global = basis.map(Arc::clone),
            Some(branch) => {
                if let Some(basis) = basis {
                    version
                        .branches
                        .insert(Arc::clone(branch), Arc::clone(basis));
                } else {
                    version.branches.remove(branch.as_ref());
                }
            }
        }
        if version.global.is_none() && version.branches.is_empty() {
            self.versions.remove(&key.1);
        }
    }
    pub(super) fn len(&self) -> usize {
        self.entries.len()
    }
}
impl PreparedIndexBasisSelection {
    pub(crate) fn selection_state(&self) -> Arc<super::IndexSelectionState> {
        Arc::clone(&self.state)
    }
    pub(crate) fn retain_state(&mut self, state: Arc<super::IndexSelectionState>) {
        self.state = state;
    }

    pub(crate) fn generation_is_empty(&self, index: DerivedIndexId) -> bool {
        self.state.exact.empty.contains(&index)
    }

    pub(crate) fn generation(&self, index: DerivedIndexId) -> Option<Arc<DerivedIndexGeneration>> {
        self.state.exact.generations.get(&index).map(Arc::clone)
    }
    pub(super) fn contains_generation(
        &self,
        index: DerivedIndexId,
        generation: crate::contracts::indexes::data::definition::DerivedIndexGenerationId,
    ) -> bool {
        self.state
            .exact
            .generations
            .get(&index)
            .is_some_and(|entry| entry.generation_id == generation)
    }
    pub(crate) fn remove_admitted(
        &mut self,
        index: DerivedIndexId,
        prepare: &mut dyn FnMut(u64, u64) -> Result<(), Denial>,
    ) -> Result<(), Denial> {
        self.admit_binding_edit(0, prepare)?;
        let state = Arc::make_mut(&mut self.state);
        state.remove(&index);
        Ok(())
    }
    pub(crate) fn replace_admitted(
        &mut self,
        generation: Arc<DerivedIndexGeneration>,
        prepare: &mut dyn FnMut(u64, u64) -> Result<(), Denial>,
    ) -> Result<(), Denial> {
        self.admit_binding_edit(1, prepare)?;
        self.replace(generation);
        Ok(())
    }
    pub(crate) fn replace(&mut self, generation: Arc<DerivedIndexGeneration>) {
        let state = Arc::make_mut(&mut self.state);
        let global = self.globals.contains(&generation.index_id);
        state.replace(generation, global);
    }
}
impl IndexingState {
    pub(super) fn record_basis_generation(
        &mut self,
        generation: crate::contracts::indexes::data::definition::DerivedIndexGenerationId,
    ) {
        let payload = self
            .generations
            .generation(generation)
            .expect("publication just installed its generation");
        self.bases.insert_generation(payload, &self.catalog.globals);
    }
}
impl IndexingSubsystem {
    /// Cost: two persistent map descents. The predecessor's actual root axes are supplied by the owner.
    pub(crate) fn prepare_basis_selection(
        &self,
        branch: &BranchId,
        commit: CommitId,
        version: VersionId,
        schema: SchemaVersionId,
        previous_branch: &BranchId,
        previous_commit: CommitId,
        previous_version: VersionId,
        prepare: &mut dyn FnMut(u64, u64) -> Result<(), Denial>,
    ) -> Result<PreparedIndexBasisSelection, Denial> {
        let state = self.state.read();
        let width = previous_branch.0.len().max(branch.0.len()) as u64;
        let levels = u64::from(usize::BITS - state.bases.len().leading_zeros()) + 1;
        prepare(
            levels
                .saturating_mul(128)
                .saturating_mul(width.saturating_add(1)),
            0,
        )?;
        // Only the carried basis is constructed here. Its eventual keyed catalog
        // insertion is admitted from actual protected geometry at preflight.
        prepare(width + 1, branch.0.len() as u64)?;
        let previous = state
            .bases
            .get(Some(previous_branch), previous_version)
            .ok_or(Denial::ColdReconstructionRequired)?;
        if previous.commit != previous_commit || previous.schema != schema {
            return Err(Denial::ColdReconstructionRequired);
        }
        Ok(PreparedIndexBasisSelection {
            branch: branch.clone(),
            commit,
            version,
            schema,
            state: Arc::clone(&previous.state),
            globals: state.catalog.globals.clone(),
        })
    }
}

impl IndexingSubsystem {
    pub fn publish_generation(&self, generation: DerivedIndexGeneration) {
        let _publication = self.generation_publication.enter_uncontrolled();
        let mut state = self.state.write();
        let id = generation.generation_id;
        state.generations.publish(generation);
        state.record_basis_generation(id);
    }
}

impl IndexingSubsystem {
    pub fn generation_applies(
        &self,
        index: DerivedIndexId,
        branch: Option<&BranchId>,
        version: VersionId,
        schema: SchemaVersionId,
        generation: crate::contracts::indexes::data::definition::DerivedIndexGenerationId,
    ) -> bool {
        let state = self.state.read();
        state.bases.get(branch, version).is_some_and(|basis| {
            basis.schema == schema && basis.contains_generation(index, generation)
        })
    }
}
