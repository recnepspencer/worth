use super::WorldReadmittedApplicationHome;
use crate::GlobalDirectoryOpenDenial;
use worth_execution::ExecutionRequest;
use worth_relational::facade::runtime::RelationalRuntimeDefinition;
use worth_runtime_world::facade::GlobalRelationalWorld;

impl<D, I, E, Ctx, T> WorldReadmittedApplicationHome<D, I, E, Ctx, T>
where
    D: Copy + Ord + std::fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    E: Send + Sync + 'static,
    Ctx: Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    /// Installs the global Native meaning before the Home begins serving it.
    pub fn install_global_relational(
        &mut self,
        definition: RelationalRuntimeDefinition,
        request: &ExecutionRequest<'_, '_>,
        bind_indexes: impl FnOnce(&mut GlobalRelationalWorld) -> Result<(), String>,
    ) -> Result<std::sync::Arc<GlobalRelationalWorld>, GlobalDirectoryOpenDenial> {
        self.home
            .install_global_relational(definition, request, bind_indexes)
    }

    /// The retained cross-branch reachability entries, oldest first.
    pub fn global_reachability_entries(
        &self,
    ) -> Result<Vec<Vec<u8>>, crate::GlobalReachabilityReadDenial> {
        self.home.global_reachability_entries()
    }
}
