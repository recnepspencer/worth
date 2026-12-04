use crate::history::retention::RetentionBusy;
pub mod source_retirement;
pub use source_retirement::RelationalSourceRootSlot;
pub mod component_capture;
use indexmap::IndexMap;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, RwLock};

use crate::history::data::BranchId;

use crate::branch::reference::RelationalBranchCellCheckpoint;
use crate::branch::reference::RelationalBranchReferenceCell;
pub mod checkpoint_capture;
pub use checkpoint_capture::{
    CheckpointBranchMetadata, CheckpointBranchMetadataCaptureDenial, CheckpointBranchMetadataFields,
};

#[derive(Debug, Default)]
struct RelationalBranchRegistryState {
    cells: IndexMap<BranchId, RelationalBranchReferenceCell>,
    retired_names: HashSet<BranchId>,
    reserved_targets: HashSet<BranchId>,
}

trait BranchRegistryBacking: std::fmt::Debug + Send + Sync {
    fn state(&self) -> &RwLock<RelationalBranchRegistryState>;
}
impl BranchRegistryBacking for RwLock<RelationalBranchRegistryState> {
    fn state(&self) -> &RwLock<RelationalBranchRegistryState> {
        self
    }
}

/// Cloneable owner of runtime-affine branch-reference cells and target names.
#[derive(Debug, Clone)]
pub struct RelationalBranchReferenceRegistry {
    state: Arc<dyn BranchRegistryBacking>,
}

impl Default for RelationalBranchReferenceRegistry {
    fn default() -> Self {
        Self {
            state: Arc::new(RwLock::<RelationalBranchRegistryState>::default()),
        }
    }
}

/// Move-only owner-issued custody for one exact Relational fork destination.
///
/// The registry and active bit are intentionally private. A caller can carry
/// or drop this reservation, but cannot forge, clone, serialize, or install it
/// outside the owner that issued it.
#[derive(Debug)]
pub struct RelationalForkTargetReservation {
    registry: RelationalBranchReferenceRegistry,
    branch_id: BranchId,
    active: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelationalForkTargetReservationDenial {
    Duplicate,
    Retired,
}

impl RelationalBranchReferenceRegistry {
    pub fn try_memory_targets_empty(&self) -> Result<bool, RetentionBusy> {
        let state = match self.state.state().try_read() {
            Ok(value) => value,
            Err(std::sync::TryLockError::Poisoned(error)) => error.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => return Err(RetentionBusy),
        };
        Ok(state.reserved_targets.is_empty())
    }

    /// After actual lifecycle quiescence the dense cells cannot reorder. Keep
    /// the original cells/root data while retiring one genuine head token.
    pub fn try_retire_stopped_head(&self, index: usize) -> Result<Option<bool>, RetentionBusy> {
        let state = match self.state.state().try_read() {
            Ok(value) => value,
            Err(std::sync::TryLockError::Poisoned(error)) => error.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => return Err(RetentionBusy),
        };
        let Some((_, cell)) = state.cells.get_index(index) else {
            return Ok(Some(true));
        };
        if !cell.basis_registry.try_memory_empty()? {
            return Ok(None);
        }
        cell.head_retention().try_retire_stopped_head()?;
        Ok(Some(false))
    }
    pub fn owns_reservation(&self, reservation: &RelationalForkTargetReservation) -> bool {
        self.same_owner(&reservation.registry)
    }

    fn same_owner(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.state, &other.state)
    }

    pub fn detached_owner_snapshot(&self) -> Self {
        let (cells, retired_names) = {
            let state = self.read();
            (state.cells.clone(), state.retired_names.clone())
        };
        Self {
            state: Arc::new(RwLock::new(RelationalBranchRegistryState {
                cells: cells
                    .into_iter()
                    .map(|(id, cell)| (id, cell.detached_owner_snapshot()))
                    .collect(),
                retired_names,
                reserved_targets: HashSet::new(),
            })),
        }
    }

    pub fn from_main(main: RelationalBranchReferenceCell) -> Self {
        let branch_id = main.identity().branch_id().clone();
        Self {
            state: Arc::new(RwLock::new(RelationalBranchRegistryState {
                cells: IndexMap::from([(branch_id, main)]),
                ..Default::default()
            })),
        }
    }

    pub fn get(&self, branch_id: &BranchId) -> Option<RelationalBranchReferenceCell> {
        self.read().cells.get(branch_id).cloned()
    }

    pub fn insert(&self, cell: RelationalBranchReferenceCell) {
        self.write()
            .cells
            .insert(cell.identity().branch_id().clone(), cell);
    }

    pub fn remove(&self, branch_id: &BranchId) -> Option<RelationalBranchReferenceCell> {
        self.write().cells.swap_remove(branch_id)
    }

    pub fn contains(&self, branch_id: &BranchId) -> bool {
        self.read().cells.contains_key(branch_id)
    }

    pub fn len(&self) -> usize {
        self.read().cells.len()
    }

    pub fn is_empty(&self) -> bool {
        self.read().cells.is_empty()
    }

    pub fn keys(&self) -> Vec<BranchId> {
        self.read().cells.keys().cloned().collect()
    }

    pub fn values(&self) -> Vec<RelationalBranchReferenceCell> {
        self.read().cells.values().cloned().collect()
    }

    pub fn take_all(&self) -> BTreeMap<BranchId, RelationalBranchReferenceCell> {
        std::mem::take(&mut self.write().cells)
            .into_iter()
            .collect()
    }

    pub fn restore_all(&self, cells: BTreeMap<BranchId, RelationalBranchReferenceCell>) {
        self.write().cells = cells.into_iter().collect();
    }

    pub fn checkpoints(&self) -> Vec<RelationalBranchCellCheckpoint> {
        let mut checkpoints = self
            .values()
            .iter()
            .map(RelationalBranchReferenceCell::checkpoint)
            .collect::<Vec<_>>();
        checkpoints.sort_by(|left, right| left.branch_id.cmp(&right.branch_id));
        checkpoints
    }

    /// Every branch's lifecycle posture, in branch order.
    pub fn lifecycle_postures(
        &self,
    ) -> Vec<crate::durability::data::branch_lifecycle_images::DurableBranchLifecycleImage> {
        let mut postures = self
            .values()
            .iter()
            .map(|cell| {
                crate::durability::data::branch_lifecycle_images::DurableBranchLifecycleImage {
                    branch_id: cell.identity().branch_id().clone(),
                    posture: cell.lifecycle_posture(),
                }
            })
            .collect::<Vec<_>>();
        postures.sort_by(|left, right| left.branch_id.cmp(&right.branch_id));
        postures
    }

    /// Whether `branch_id` is retired already or fits beside the others.
    pub fn admits_name_retirement(&self, branch_id: &BranchId, maximum_names: usize) -> bool {
        let state = self.read();
        state.retired_names.contains(branch_id) || state.retired_names.len() < maximum_names
    }

    pub fn retire_name(&self, branch_id: BranchId) {
        self.write().retired_names.insert(branch_id);
    }

    pub fn is_name_retired(&self, branch_id: &BranchId) -> bool {
        self.read().retired_names.contains(branch_id)
    }

    /// Every retired name, sorted.
    pub fn retired_names(&self) -> Vec<BranchId> {
        let mut names = self
            .read()
            .retired_names
            .iter()
            .cloned()
            .collect::<Vec<_>>();
        names.sort();
        names
    }

    /// Replace the retired names with `names`. A name a registered branch
    /// still uses is refused: a branch is retired only by its deletion, which
    /// removes it or marks it deleting.
    pub fn restore_retired_names(&self, names: &[BranchId]) -> Result<(), String> {
        // Recovery owns a quiescent registry. Observe cells before the leaf
        // registry lock: no registry holder may wait on branch state.
        let postures = self
            .lifecycle_postures()
            .into_iter()
            .map(|image| (image.branch_id, image.posture))
            .collect::<HashMap<_, _>>();
        let mut state = self.write();
        let mut restored = HashSet::with_capacity(names.len());
        for name in names {
            let deleting = postures.get(name).is_some_and(|posture| {
                *posture == crate::branch::lifecycle::RelationalBranchLifecyclePosture::Deleting
            });
            if state.cells.contains_key(name) && !deleting {
                return Err(format!(
                    "retired branch name `{}` names a live branch",
                    name.0
                ));
            }
            if !restored.insert(name.clone()) {
                return Err(format!(
                    "retired branch name `{}` is recorded twice",
                    name.0
                ));
            }
        }
        for (name, posture) in &postures {
            if *posture == crate::branch::lifecycle::RelationalBranchLifecyclePosture::Deleting
                && !restored.contains(name)
            {
                return Err(format!("deleting branch `{}` has no retired name", name.0));
            }
        }
        state.retired_names = restored;
        Ok(())
    }

    pub fn reserve_fork_target(
        &self,
        branch_id: BranchId,
    ) -> Result<RelationalForkTargetReservation, RelationalForkTargetReservationDenial> {
        let mut state = self.write();
        if state.retired_names.contains(&branch_id) {
            return Err(RelationalForkTargetReservationDenial::Retired);
        }
        if state.cells.contains_key(&branch_id) || !state.reserved_targets.insert(branch_id.clone())
        {
            return Err(RelationalForkTargetReservationDenial::Duplicate);
        }
        Ok(RelationalForkTargetReservation {
            registry: self.clone(),
            branch_id,
            active: true,
        })
    }

    fn read(&self) -> std::sync::RwLockReadGuard<'_, RelationalBranchRegistryState> {
        self.state
            .state()
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn write(&self) -> std::sync::RwLockWriteGuard<'_, RelationalBranchRegistryState> {
        self.state
            .state()
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl RelationalForkTargetReservation {
    /// Exact destination name reserved by the issuing Relational owner.
    pub fn branch_id(&self) -> &BranchId {
        &self.branch_id
    }

    pub(crate) fn install(mut self, cell: RelationalBranchReferenceCell) {
        let mut state = self.registry.write();
        assert_eq!(
            /* Proof: RelationalForkTargetReservation is non-Clone and reserve_target exclusively inserts its reserved name only when the live cell is absent. prepare_fork_target constructs the cell using reservation.branch_id(); only this consuming install or Drop removes the reservation. */
            cell.identity().branch_id(),
            &self.branch_id
        );
        assert!(
            /* Proof: RelationalForkTargetReservation is non-Clone and reserve_target exclusively inserts its reserved name only when the live cell is absent. prepare_fork_target constructs the cell using reservation.branch_id(); only this consuming install or Drop removes the reservation. */
            state.reserved_targets.remove(&self.branch_id)
        );
        assert!(
            /* Proof: RelationalForkTargetReservation is non-Clone and reserve_target exclusively inserts its reserved name only when the live cell is absent. prepare_fork_target constructs the cell using reservation.branch_id(); only this consuming install or Drop removes the reservation. */
            state.cells.insert(self.branch_id.clone(), cell).is_none()
        );
        self.active = false;
    }
}

impl Drop for RelationalForkTargetReservation {
    fn drop(&mut self) {
        if self.active {
            self.registry
                .write()
                .reserved_targets
                .remove(&self.branch_id);
        }
    }
}
