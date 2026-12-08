use std::ops::Deref;
use std::sync::Arc;

use super::{PhysicalStoreInstanceParts, ServingPhysicalRuntime};
use crate::physical_runtime::shutdown::{InFlightOpGuard, ShutdownFenceDenial};

/// A serving operation keeps its resources alive only until that call ends.
pub(in crate::physical_runtime) struct ServingParts<'a> {
    parts: Arc<PhysicalStoreInstanceParts>,
    _operation: InFlightOpGuard<'a>,
}

impl Deref for ServingParts<'_> {
    type Target = PhysicalStoreInstanceParts;

    fn deref(&self) -> &Self::Target {
        &self.parts
    }
}

impl ServingPhysicalRuntime {
    pub(in crate::physical_runtime) fn admit_parts(
        &self,
    ) -> Result<ServingParts<'_>, ShutdownFenceDenial> {
        let operation = self.fence.enter_op()?;
        let parts = self
            .parts
            .load_full()
            .expect("admitted work precedes teardown");
        Ok(ServingParts {
            parts,
            _operation: operation,
        })
    }

    pub(in crate::physical_runtime) fn enter_serving_operation(
        &self,
    ) -> Result<InFlightOpGuard<'_>, ShutdownFenceDenial> {
        self.fence.enter_op()
    }

    pub(in crate::physical_runtime) fn check_serving_admission(
        &self,
    ) -> Result<(), ShutdownFenceDenial> {
        self.fence.check_open()
    }

    pub(super) fn take_parts(&self) -> Option<PhysicalStoreInstanceParts> {
        let parts = self.parts.swap(None)?;
        Some(
            Arc::into_inner(parts)
                .unwrap_or_else(|| unreachable!("shutdown drained every serving operation")),
        )
    }

    #[cfg(feature = "certification-test-authority")]
    pub(super) fn certification_parts(&self) -> ServingParts<'_> {
        self.admit_parts()
            .expect("certification requires a serving runtime")
    }
}
