//! Reuse, by one installed schema, of the query bindings it has already
//! validated.
//!
//! `Binding::descriptor()` and `Binding::principal_binding()` are pure
//! functions of the Rust binding type. An installed schema's members and query
//! catalog are fixed when it is constructed, so validating the same binding
//! type again yields the same catalog entry and an equal principal binding.
//! Only successful validations are remembered; a hit requires the exact binding
//! identity and the binding's Rust type identity, and every miss takes the full
//! validation.
use super::{
    binding::WorthQueryCompiledApplicationQueryBinding, WorthQueryInstalledBoundPrincipal,
};
use std::any::{Any, TypeId};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};
use worth_query_declaration::facade::{
    application_query::ApplicationQueryBinding, application_schema::ApplicationSchema,
};

/// Per installed-schema instance; never shared across rebinds of the schema.
#[derive(Default)]
pub(crate) struct InstalledQueryBindingReuse {
    bindings: Mutex<BTreeMap<&'static str, RememberedQueryBinding>>,
}

struct RememberedQueryBinding {
    binding_type: TypeId,
    meaning: Arc<WorthQueryCompiledApplicationQueryBinding>,
    principal: Arc<dyn Any + Send + Sync>,
}

/// A remembered query binding's catalog entry and its shared principal binding.
pub(super) type ReusedQueryBinding<Schema, Binding> = (
    Arc<WorthQueryCompiledApplicationQueryBinding>,
    Arc<WorthQueryInstalledBoundPrincipal<Schema, Binding>>,
);

impl InstalledQueryBindingReuse {
    /// O(log validated query bindings), without allocation or descriptor rebuild.
    #[expect(
        clippy::disallowed_methods,
        reason = "Rust type identity is kept for exact admission equality; it never orders bindings"
    )]
    pub(super) fn reuse<Schema, Binding>(&self) -> Option<ReusedQueryBinding<Schema, Binding>>
    where
        Schema: ApplicationSchema,
        Binding: ApplicationQueryBinding<Schema>,
    {
        let bindings = self.bindings.lock().unwrap_or_else(PoisonError::into_inner);
        let remembered = bindings
            .get(Binding::IDENTITY)
            .filter(|remembered| remembered.binding_type == TypeId::of::<Binding>())?;
        let principal = Arc::clone(&remembered.principal).downcast().ok()?;
        Some((Arc::clone(&remembered.meaning), principal))
    }

    /// Remembers a query binding whose full validation against this schema succeeded.
    #[expect(
        clippy::disallowed_methods,
        reason = "Rust type identity is kept for exact admission equality; it never orders bindings"
    )]
    pub(super) fn remember<Schema, Binding>(
        &self,
        meaning: &Arc<WorthQueryCompiledApplicationQueryBinding>,
        principal: &Arc<WorthQueryInstalledBoundPrincipal<Schema, Binding>>,
    ) where
        Schema: ApplicationSchema,
        Binding: ApplicationQueryBinding<Schema>,
    {
        let principal: Arc<dyn Any + Send + Sync> = principal.clone();
        self.bindings
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entry(Binding::IDENTITY)
            .or_insert_with(|| RememberedQueryBinding {
                binding_type: TypeId::of::<Binding>(),
                meaning: Arc::clone(meaning),
                principal,
            });
    }
}
