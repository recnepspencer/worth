//! Dense operation slots in an admitted schema record.
use super::super::installed_contract_support::operation_denial;
use super::super::WorthQueryApplicationOperationInstallationDenialKind as DenialKind;
use super::compiled_plan::CompiledOperationPlan;
use super::*;
use std::sync::{Mutex, PoisonError};

mod sealed {
    pub trait Sealed {}
}

#[doc(hidden)]
pub trait InstalledOperationSource: sealed::Sealed + Send + Sync {
    fn installed_view(&self) -> InstalledOperationView<'_>;
}

impl sealed::Sealed for CompiledOperationPlan {}
impl InstalledOperationSource for CompiledOperationPlan {
    fn installed_view(&self) -> InstalledOperationView<'_> {
        self.view()
    }
}

/// Local to one immutable schema record. This ordinal never enters durable
/// operation identity or grants authority without its catalog's plan.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct OperationSlotId(u32);

#[doc(hidden)]
#[derive(Default)]
pub struct InstalledOperationCatalog {
    declarations: Arc<Vec<WorthQueryPortableApplicationOperationContractRecord>>,
    plans: Box<[Mutex<Option<Arc<CompiledOperationPlan>>>]>,
}

impl std::fmt::Debug for InstalledOperationCatalog {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("InstalledOperationCatalog")
            .finish_non_exhaustive()
    }
}

impl InstalledOperationCatalog {
    pub(crate) fn new(
        declarations: &Arc<Vec<WorthQueryPortableApplicationOperationContractRecord>>,
    ) -> Self {
        Self {
            declarations: Arc::clone(declarations),
            plans: (0..declarations.len()).map(|_| Mutex::new(None)).collect(),
        }
    }

    pub(super) fn slot(&self, operation: &str) -> Option<OperationSlotId> {
        self.declarations
            .binary_search_by(|candidate| candidate.operation().cmp(operation))
            .ok()
            .and_then(|index| u32::try_from(index).ok())
            .map(OperationSlotId)
    }

    fn plan(&self, slot: OperationSlotId) -> Option<Arc<CompiledOperationPlan>> {
        self.plans
            .get(slot.0 as usize)?
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub(super) fn install(
        &self,
        slot: OperationSlotId,
        lower: impl FnOnce() -> Result<
            Arc<CompiledOperationPlan>,
            WorthQueryApplicationOperationInstallationDenial,
        >,
    ) -> Result<Arc<CompiledOperationPlan>, WorthQueryApplicationOperationInstallationDenial> {
        let mut plan = self.plans[slot.0 as usize]
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(installed) = &*plan {
            return Ok(Arc::clone(installed));
        }
        let installed = lower()?;
        *plan = Some(Arc::clone(&installed));
        Ok(installed)
    }

    /// Cold-readmission snapshot in canonical declaration order.
    pub fn readmission_snapshot(&self) -> Vec<Arc<dyn InstalledOperationSource>> {
        self.plans
            .iter()
            .filter_map(|plan| {
                plan.lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .clone()
                    .map(|installed| installed as Arc<dyn InstalledOperationSource>)
            })
            .collect()
    }

    /// Retain by name for callers that do not already hold a typed slot.
    pub fn operation(&self, name: &str) -> Option<Arc<dyn InstalledOperationSource>> {
        self.plan(self.slot(name)?)
            .map(|installed| installed as Arc<dyn InstalledOperationSource>)
    }

    pub(crate) fn contains_plan<S, O, I>(
        &self,
        installed: &WorthQueryInstalledApplicationOperation<S, O, I>,
    ) -> bool {
        self.plans
            .get(installed.core.slot.0 as usize)
            .is_some_and(|plan| {
                plan.lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .as_ref()
                    .is_some_and(|plan| Arc::ptr_eq(plan, &installed.core))
            })
    }
}

impl<S, O: 'static, I: 'static> WorthQueryInstalledApplicationOperation<S, O, I> {
    #[expect(
        clippy::disallowed_methods,
        reason = "Rust type identity is used only for exact admission equality"
    )]
    pub(super) fn from_plan(
        plan: Arc<CompiledOperationPlan>,
    ) -> Result<Self, WorthQueryApplicationOperationInstallationDenial> {
        if plan.operation_type_id != std::any::TypeId::of::<O>()
            || plan.input_type_id != std::any::TypeId::of::<I>()
        {
            return Err(operation_denial(
                DenialKind::OperationMeaningChanged,
                &plan.operation,
            ));
        }
        Ok(Self {
            core: plan,
            _marker: PhantomData,
        })
    }

    pub(crate) fn slot_id(&self) -> OperationSlotId {
        self.core.slot
    }

    pub(crate) fn from_slot(
        catalog: &InstalledOperationCatalog,
        slot: OperationSlotId,
        name: &str,
    ) -> Result<Self, WorthQueryApplicationOperationInstallationDenial> {
        Self::from_plan(
            catalog
                .plan(slot)
                .ok_or_else(|| operation_denial(DenialKind::OperationNotInstalled, name))?,
        )
    }
}
