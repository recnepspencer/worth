//! Reuse, by one installed schema, of the operations it has already installed.
//!
//! An installed schema's inputs to `install_executable_operation` are immutable
//! and its shared catalog only ever gains entries, so installing the same
//! `(name, Operation, Input)` again yields an operation equal to the first and
//! registers against the same catalog entry. Only successful, registered
//! installations are remembered; a hit requires the exact requested name and
//! both Rust type identities, and every miss takes the full installation.
use super::backing::InstalledOperationBacking;
use super::WorthQueryInstalledApplicationOperation;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

/// Per installed-schema instance; never shared across rebinds of the schema.
#[derive(Default)]
pub(crate) struct InstalledOperationReuse {
    operations: Mutex<BTreeMap<String, Arc<InstalledOperationBacking>>>,
}

impl InstalledOperationReuse {
    /// O(log installed operations), without allocation or compilation.
    #[expect(
        clippy::disallowed_methods,
        reason = "Rust type identity is kept for exact admission equality; it never orders operations"
    )]
    pub(super) fn reuse<Operation: 'static, Input: 'static>(
        &self,
        operation: &str,
    ) -> Option<Arc<InstalledOperationBacking>> {
        let (operation_type, input_type) = (
            std::any::TypeId::of::<Operation>(),
            std::any::TypeId::of::<Input>(),
        );
        self.operations
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(operation)
            .filter(|installed| {
                installed.operation_type_id == operation_type
                    && installed.input_type_id == input_type
            })
            .map(Arc::clone)
    }

    /// Remembers an installation its catalog has accepted under `operation`.
    pub(super) fn remember(&self, operation: &str, installed: &Arc<InstalledOperationBacking>) {
        self.operations
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entry(operation.to_owned())
            .or_insert_with(|| Arc::clone(installed));
    }
}

impl<Schema, Operation: 'static, Input: 'static>
    WorthQueryInstalledApplicationOperation<Schema, Operation, Input>
{
    /// The operation this schema instance already installed under `operation`.
    pub(super) fn reused(reuse: &InstalledOperationReuse, operation: &str) -> Option<Self> {
        reuse.reuse::<Operation, Input>(operation).map(|core| Self {
            core,
            _marker: std::marker::PhantomData,
        })
    }

    /// Called only after the shared catalogue accepted this installation.
    pub(super) fn remember_in(&self, reuse: &InstalledOperationReuse, operation: &str) {
        reuse.remember(operation, &self.core);
    }
}
