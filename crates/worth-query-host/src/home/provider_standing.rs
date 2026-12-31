//! A co-hosted identity provider's word on who stands in an application
//! home: the weak binding it holds to each application, and the one list of
//! applications every handle on the provider's home publishes standing to.
//! The list is reachable only locked, and holds no binding of the home that
//! owns it, so a provider's standing change never rewrites the principal it
//! is changing.

use std::sync::{Arc, MutexGuard, Weak};

use worth_authz::PrincipalStatus;

use super::{Core, Governance, Home};
use crate::Error;
use worth_query_decl::EntityId;

/// A provider's weak binding to an application directory. It may only
/// veto local standing or withdraw its own veto, never grant local access.
#[derive(Clone)]
pub struct StandingBinding(Weak<Core>);

impl<P> Home<P> {
    /// Bind a co-hosted identity provider without keeping this home open.
    #[inline]
    pub fn standing_binding(&self) -> StandingBinding
    where
        P: worth_query_decl::WorthProgram,
    {
        StandingBinding(Arc::downgrade(&self.core))
    }

    /// The directories this home, as their identity provider, publishes
    /// standing to, locked: one list for this open of the home, shared by
    /// every handle on it. A standing change holds it from its commit to
    /// its publication, and a new binding from its catch-up to joining the
    /// list, so neither misses the other whichever handle made it.
    #[inline]
    pub fn lock_standing_bindings(&self) -> Result<StandingBindings<'_>, Error>
    where
        P: worth_query_decl::WorthProgram,
    {
        Ok(StandingBindings {
            owner: &self.core,
            bound: self.core.standing_bindings.lock()?,
        })
    }

    /// Whether `other` is a handle on this same open of the home, whatever
    /// program either declares it with.
    #[inline]
    pub fn is_same_open<O>(&self, other: &Home<O>) -> bool {
        Arc::ptr_eq(&self.core, &other.core)
    }
}

/// The applications a provider's home publishes standing to, held locked
/// until dropped. It only admits an application other than its own home,
/// publishes to every one, and forgets those closed.
pub struct StandingBindings<'h> {
    owner: &'h Core,
    bound: MutexGuard<'h, Vec<StandingBinding>>,
}

impl StandingBindings<'_> {
    /// Adds `binding`, unless it binds the home owning this list, whose own
    /// standing changes it would rewrite: false then, adding nothing.
    #[must_use]
    pub fn register(&mut self, binding: StandingBinding) -> bool {
        if std::ptr::eq(binding.0.as_ptr(), self.owner) {
            return false;
        }
        self.bound.push(binding);
        true
    }

    /// Publishes the provider's standing of `key` to every application
    /// still open, forgetting those closed. One that refuses stays listed
    /// and the others are still told; the last refusal is returned.
    pub fn publish(&mut self, key: &[u8], active: bool) -> Result<(), Error> {
        self.reconcile(|app| app.set_active(key, active))
    }

    /// Visits every still-open bound application, forgetting those closed.
    /// An application that refuses stays listed; returns the last refusal.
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

    /// How many applications are listed, closed ones not yet forgotten
    /// included.
    pub fn len(&self) -> usize {
        self.bound.len()
    }

    /// Whether no application is listed.
    pub fn is_empty(&self) -> bool {
        self.bound.is_empty()
    }
}

impl StandingBinding {
    /// The active local principal answering this directory key.
    pub fn active_principal(&self, key: &[u8]) -> Option<EntityId> {
        let core = self.0.upgrade()?;
        let (id, status) = Governance::new(&core).find_principal(key).ok()?;
        (status == PrincipalStatus::Active).then_some(id)
    }

    /// Publish the provider's standing. False means the home was dropped.
    pub fn set_active(&self, key: &[u8], active: bool) -> Result<bool, Error> {
        self.set_standings([(key, active)])
    }

    /// Publish the provider's standing of every directory key in one
    /// transaction: all of them land or none. Each is idempotent; an
    /// active one for a key this home never registered records nothing,
    /// an inactive one vetoes the key before it registers. False means
    /// the home was dropped.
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
        Governance::new(&core).change(|tx| {
            (standings.iter()).try_for_each(|&(who, active)| tx.set_provider_standing(who, active))
        })?;
        Ok(true)
    }
}
