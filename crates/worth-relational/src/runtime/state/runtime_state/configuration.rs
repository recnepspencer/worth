use std::sync::{Arc, RwLock};

use worth_relational_contracts::internal_port::ThreadSafeArc;

use crate::runtime::{RelationalRuntimeConfig, SchemaContractRuntimeSubsystem};

pub(crate) use super::configuration_snapshot::RelationalRuntimeConfigurationSnapshot;

/// The one authority for a relational runtime's configuration.
///
/// The owner reconfigures through this cell rather than through exclusive
/// access to the runtime state, because an exclusive runtime borrow does not
/// prove exclusive state access: independently borrowable services read the
/// same configuration concurrently from other threads. Every change replaces
/// the snapshot as one value, so a service holding a snapshot keeps reading a
/// coherent configuration for the whole operation and no second copy has to be
/// kept in step.
#[derive(Debug)]
pub(crate) struct RelationalRuntimeConfiguration {
    state: ThreadSafeArc<RwLock<RelationalRuntimeConfigurationSnapshot>>,
}

/// Cloneable read binding carried by narrow runtime-owned services.
#[derive(Debug, Clone)]
pub(crate) struct RelationalRuntimeConfigurationBinding {
    state: ThreadSafeArc<RwLock<RelationalRuntimeConfigurationSnapshot>>,
}

impl RelationalRuntimeConfiguration {
    pub(in crate::runtime) fn new(
        config: RelationalRuntimeConfig,
        schema_contract_runtime: SchemaContractRuntimeSubsystem,
    ) -> Self {
        Self {
            state: ThreadSafeArc::new(RwLock::new(RelationalRuntimeConfigurationSnapshot {
                config: Arc::new(config),
                schema_contract_runtime: Arc::new(schema_contract_runtime),
            })),
        }
    }

    pub(crate) fn binding(&self) -> RelationalRuntimeConfigurationBinding {
        RelationalRuntimeConfigurationBinding {
            state: self.state.clone(),
        }
    }

    /// The configuration in force right now.
    ///
    /// One read acquisition and two pointer clones. Hoist it once per operation
    /// rather than reaching for it per field: the returned value stays coherent
    /// for as long as the caller holds it, and no lock is held after it returns.
    pub(crate) fn snapshot(&self) -> RelationalRuntimeConfigurationSnapshot {
        self.read().clone()
    }

    /// Owner-side configuration edit reserved for runtime test support.
    #[cfg(test)]
    pub(in crate::runtime) fn update(&self, edit: impl FnOnce(&mut RelationalRuntimeConfig)) {
        let mut state = self.write();
        edit(Arc::make_mut(&mut state.config));
    }

    fn read(&self) -> std::sync::RwLockReadGuard<'_, RelationalRuntimeConfigurationSnapshot> {
        self.state
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    #[cfg(test)]
    fn write(&self) -> std::sync::RwLockWriteGuard<'_, RelationalRuntimeConfigurationSnapshot> {
        self.state
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl RelationalRuntimeConfigurationBinding {
    pub(in crate::runtime) fn try_home_promotion(
        &self,
    ) -> Option<std::sync::RwLockWriteGuard<'_, RelationalRuntimeConfigurationSnapshot>> {
        match self.state.try_write() {
            Ok(guard) => Some(guard),
            Err(std::sync::TryLockError::Poisoned(cause)) => Some(cause.into_inner()),
            Err(std::sync::TryLockError::WouldBlock) => None,
        }
    }

    /// Hold the configuration epoch through preparation or publication. The owner
    /// takes the matching write guard across initial branch and schema cutover.
    pub(crate) fn operation(
        &self,
    ) -> std::sync::RwLockReadGuard<'_, RelationalRuntimeConfigurationSnapshot> {
        self.state
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub(in crate::runtime) fn initial_installation(
        &self,
    ) -> std::sync::RwLockWriteGuard<'_, RelationalRuntimeConfigurationSnapshot> {
        self.state
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub(crate) fn snapshot(&self) -> RelationalRuntimeConfigurationSnapshot {
        self.state
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }
}
