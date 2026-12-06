//! The Home's global Native receiver and its separately selected checkpoint.
pub(crate) mod checkpoint;
mod selection;

use selection::GlobalCheckpointSelection;
use std::sync::{Arc, Mutex};
use worth_execution::ExecutionRequest;
use worth_relational::facade::runtime::RelationalRuntimeDefinition;
use worth_runtime_world::facade::{GlobalRelationalRecoveryDenial, GlobalRelationalWorld};
use worth_store::physical_runtime::ServingPhysicalRuntime;
use worth_store_relational::{
    GlobalRelationalSection, OpenedGlobalRelationalSection, RelationalSectionReadmissionDenial,
};

/// The global Native runtime sharing this Home's physical Store.
pub(crate) struct DirectoryGlobalRelationalWorld {
    world: Arc<GlobalRelationalWorld>,
    section: GlobalRelationalSection,
    selection: Arc<GlobalCheckpointSelection>,
    checkpoint: Mutex<checkpoint::GlobalCheckpointState>,
    serving: Arc<ServingPhysicalRuntime>,
}

#[derive(Debug)]
pub enum GlobalDirectoryOpenDenial {
    AlreadyInstalled,
    Store(RelationalSectionReadmissionDenial),
    Recovery(GlobalRelationalRecoveryDenial),
    Index(String),
}

impl crate::ReadmittedApplicationHome {
    pub(crate) fn install_global_relational(
        &mut self,
        definition: RelationalRuntimeDefinition,
        request: &ExecutionRequest<'_, '_>,
        bind_indexes: impl FnOnce(&mut GlobalRelationalWorld) -> Result<(), String>,
    ) -> Result<Arc<GlobalRelationalWorld>, GlobalDirectoryOpenDenial> {
        if self.context.global_relational.is_some() {
            return Err(GlobalDirectoryOpenDenial::AlreadyInstalled);
        }
        let mut global = DirectoryGlobalRelationalWorld::open(self, definition, request)?;
        bind_indexes(Arc::get_mut(&mut global.world).expect("unpublished global receiver"))
            .map_err(GlobalDirectoryOpenDenial::Index)?;
        let world = global.world.clone();
        let global = Arc::new(global);
        self.context
            .checkpoint
            .global_relational
            .set(Arc::downgrade(&global))
            .map_err(|_| GlobalDirectoryOpenDenial::AlreadyInstalled)?;
        self.context.global_relational = Some(global);
        Ok(world)
    }
}

impl DirectoryGlobalRelationalWorld {
    pub(crate) fn open(
        home: &crate::ReadmittedApplicationHome,
        definition: RelationalRuntimeDefinition,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<Self, GlobalDirectoryOpenDenial> {
        use GlobalDirectoryOpenDenial as Denial;
        let selection = Arc::new(GlobalCheckpointSelection::default());
        let serving = home.context.serving.clone();
        let OpenedGlobalRelationalSection {
            section,
            medium,
            recovery,
        } = GlobalRelationalSection::open(
            serving.clone(),
            crate::open::physical_admission::placement(),
            selection.clone(),
            request,
        )
        .map_err(Denial::Store)?;
        let covered = recovery
            .checkpoint()
            .map_or(0, |checkpoint| checkpoint.covered().0);
        let world = if recovery.checkpoint().is_none() && recovery.tail().is_empty() {
            GlobalRelationalWorld::durable(home.home_identity(), definition, medium)
                .map_err(GlobalRelationalRecoveryDenial::Construction)
        } else {
            GlobalRelationalWorld::recover(
                home.home_identity(),
                definition,
                medium,
                recovery,
                request,
            )
        }
        .map_err(Denial::Recovery)?;
        Ok(Self {
            world: Arc::new(world),
            section,
            selection,
            checkpoint: Mutex::new(checkpoint::GlobalCheckpointState::new(covered)),
            serving,
        })
    }
}
