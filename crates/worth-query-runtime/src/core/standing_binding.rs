//! A co-hosted identity provider's weak binding to an application directory.

use std::sync::{Arc, MutexGuard, Weak};

use worth_authz::PrincipalStatus;
use worth_query_decl::EntityId;

use super::Core;
use crate::Error;

/// A provider's weak binding to an application directory. It may only veto
/// local standing or withdraw its own veto, never grant local access.
#[derive(Clone)]
pub struct StandingBinding(Weak<Core>);

impl StandingBinding {
    pub fn from_core(core: &Arc<Core>) -> Self {
        Self(Arc::downgrade(core))
    }

    /// The active local principal answering this directory key.
    pub fn active_principal(&self, key: &[u8]) -> Option<EntityId> {
        let core = self.0.upgrade()?;
        core.require_open().ok()?;
        let principal = core.lowered.schema().principal_named(key);
        let status = core.rel.principal_status(principal).ok()?;
        (status == PrincipalStatus::Active).then_some(principal)
    }

    /// Publish the provider's standing. False means the home was dropped.
    pub fn set_active(&self, key: &[u8], active: bool) -> Result<bool, Error> {
        self.set_standings([(key, active)])
    }

    /// Publish the provider's standing of every directory key in one transaction.
    pub fn set_standings<'k>(
        &self,
        standings: impl IntoIterator<Item = (&'k [u8], bool)>,
    ) -> Result<bool, Error> {
        let Some(core) = self.0.upgrade() else {
            return Ok(false);
        };
        let schema = core.lowered.schema();
        let standings: Vec<_> = (standings.into_iter())
            .map(|(key, active)| (schema.principal_named(key), active))
            .collect();
        core.govern_raw(|tx| {
            (standings.iter())
                .try_for_each(|&(who, active)| tx.set_provider_standing(who, active))?;
            Ok::<(), Error>(())
        })?;
        Ok(true)
    }
}

/// The applications a provider's home publishes standing to, held locked until dropped.
pub struct StandingBindings<'h> {
    owner: &'h Core,
    bound: MutexGuard<'h, Vec<StandingBinding>>,
}

impl<'h> StandingBindings<'h> {
    pub fn lock(core: &'h Core) -> Result<Self, Error> {
        Ok(Self {
            owner: core,
            bound: core.standing_bindings.lock()?,
        })
    }

    /// Adds `binding`, unless it binds the home owning this list.
    #[must_use]
    pub fn register(&mut self, binding: StandingBinding) -> bool {
        if std::ptr::eq(binding.0.as_ptr(), self.owner) {
            return false;
        }
        self.bound.push(binding);
        true
    }

    /// Publishes the provider's standing of `key` to every open application.
    pub fn publish(&mut self, key: &[u8], active: bool) -> Result<(), Error> {
        self.reconcile(|app| app.set_active(key, active))
    }

    /// Visits every still-open bound application, forgetting those closed.
    pub fn reconcile<E>(
        &mut self,
        mut each: impl FnMut(&StandingBinding) -> Result<bool, E>,
    ) -> Result<(), E> {
        let mut result = Ok(());
        self.bound.retain(|app| match each(app) {
            Ok(open) => open,
            Err(error) => {
                result = Err(error);
                true
            }
        });
        result
    }

    pub fn len(&self) -> usize {
        self.bound.len()
    }

    pub fn is_empty(&self) -> bool {
        self.bound.is_empty()
    }
}
