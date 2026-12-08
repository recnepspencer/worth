//! Reuse, by one installed schema, of the mutation bindings it has already
//! validated.
//!
//! `Binding::descriptor()` and `Binding::principal_binding()` are pure
//! functions of the Rust binding type. An installed schema's members and
//! mutation catalog are fixed when it is constructed, so validating the same
//! binding type again yields the same catalog entry and an equal principal
//! binding. Only successful validations are remembered; a hit requires the
//! exact binding identity and the binding's Rust type identity, and every miss
//! takes the full validation.
use super::{
    WorthQueryCompiledApplicationMutationBinding, WorthQueryInstalledBoundMutationPrincipal,
};
use crate::application_operation::OperationSlotId;
use std::any::{Any, TypeId};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};
use worth_query_declaration::facade::{
    application_operation::ApplicationMutationBinding, application_schema::ApplicationSchema,
};

/// Per installed-schema instance; never shared across rebinds of the schema.
#[derive(Default)]
pub(crate) struct InstalledMutationBindingReuse {
    bindings: Mutex<BTreeMap<&'static str, RememberedMutationBinding>>,
}

struct RememberedMutationBinding {
    binding_type: TypeId,
    meaning: Arc<WorthQueryCompiledApplicationMutationBinding>,
    principal: Arc<dyn Any + Send + Sync>,
    operation_slot: OperationSlotId,
}

/// A remembered binding's catalog entry and its shared principal binding.
pub(super) type ReusedMutationBinding<Schema, Binding> = (
    Arc<WorthQueryCompiledApplicationMutationBinding>,
    Arc<WorthQueryInstalledBoundMutationPrincipal<Schema, Binding>>,
    OperationSlotId,
);

impl InstalledMutationBindingReuse {
    /// O(log validated bindings), without allocation or descriptor rebuild.
    #[expect(
        clippy::disallowed_methods,
        reason = "Rust type identity is kept for exact admission equality; it never orders bindings"
    )]
    pub(super) fn reuse<Schema, Binding>(&self) -> Option<ReusedMutationBinding<Schema, Binding>>
    where
        Schema: ApplicationSchema,
        Binding: ApplicationMutationBinding<Schema>,
    {
        let bindings = self.bindings.lock().unwrap_or_else(PoisonError::into_inner);
        let remembered = bindings
            .get(Binding::IDENTITY)
            .filter(|remembered| remembered.binding_type == TypeId::of::<Binding>())?;
        let principal = Arc::clone(&remembered.principal).downcast().ok()?;
        Some((
            Arc::clone(&remembered.meaning),
            principal,
            remembered.operation_slot,
        ))
    }

    /// Remembers a binding whose full validation against this schema succeeded.
    #[expect(
        clippy::disallowed_methods,
        reason = "Rust type identity is kept for exact admission equality; it never orders bindings"
    )]
    pub(super) fn remember<Schema, Binding>(
        &self,
        meaning: &Arc<WorthQueryCompiledApplicationMutationBinding>,
        principal: &Arc<WorthQueryInstalledBoundMutationPrincipal<Schema, Binding>>,
        operation_slot: OperationSlotId,
    ) where
        Schema: ApplicationSchema,
        Binding: ApplicationMutationBinding<Schema>,
    {
        let principal: Arc<dyn Any + Send + Sync> = principal.clone();
        self.bindings
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entry(Binding::IDENTITY)
            .or_insert_with(|| RememberedMutationBinding {
                binding_type: TypeId::of::<Binding>(),
                meaning: Arc::clone(meaning),
                principal,
                operation_slot,
            });
    }
}
