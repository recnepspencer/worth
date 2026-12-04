//! Delegate retirement legality to the actual source that owns Native custody.
use super::WorthQueryPrimaryGraph;
use crate::domain_computation::execution_runtime::product_world::{
    RetiringRelationalSource, WorthQueryRelationalSourceOwner,
};
use crate::domain_computation::primary_graph::WorthQueryHomeRetirementDenial;
use std::sync::Mutex;
use worth_execution::{ExecutionMemoryReservation, ExecutionRequest};
use worth_relational::facade::runtime::RelationalRuntime;

/// The serving graph and its integration copies each retire their actual
/// local source share. No live accessor escapes the owning post-seal Query.
pub struct PrimaryGraphSourceCustody {
    serving: Option<WorthQueryRelationalSourceOwner>,
    pub invalidation_owner: std::sync::Arc<super::super::SourceInvalidationOwner>,
    retiring: Mutex<Option<PreparedSourceRetirement>>,
}
struct PreparedSourceRetirement {
    backing: Box<SourceRetirementBacking>,
    _funding: Option<ExecutionMemoryReservation>,
}
struct SourceRetirementBacking {
    original: Option<RetiringRelationalSource>,
}
impl PrimaryGraphSourceCustody {
    #[doc(hidden)]
    pub fn invalidation_owner_for_test(
        &self,
    ) -> &std::sync::Arc<super::super::SourceInvalidationOwner> {
        &self.invalidation_owner
    }

    pub(super) fn new(
        serving: WorthQueryRelationalSourceOwner,
        invalidation_owner: std::sync::Arc<super::super::SourceInvalidationOwner>,
    ) -> Self {
        Self {
            serving: Some(serving),
            invalidation_owner,
            retiring: Mutex::new(None),
        }
    }

    pub fn attach_home_source(
        source: worth_runtime_bridge::facade::RuntimeBridgeRelationalSource,
        receipt: &worth_relational::facade::runtime::RelationalInitialSchemaInstallationReceipt,
        invalidation_owner: std::sync::Arc<super::super::SourceInvalidationOwner>,
    ) -> Result<Self, impl std::fmt::Debug> {
        WorthQueryRelationalSourceOwner::attach_home_source(
            source,
            receipt,
            std::sync::Arc::clone(&invalidation_owner) as _,
        )
        .map(|serving| Self::new(serving, invalidation_owner))
    }
    pub fn stage_home_transition_source(
        source: worth_runtime_bridge::facade::RuntimeBridgeRelationalSource,
        target: &worth_relational::facade::runtime::PreparedRelationalHomeProgramContracts,
        invalidation_owner: std::sync::Arc<super::super::SourceInvalidationOwner>,
    ) -> Result<Self, impl std::fmt::Debug + use<>> {
        WorthQueryRelationalSourceOwner::stage_home_transition_source(
            source,
            target,
            std::sync::Arc::clone(&invalidation_owner) as _,
        )
        .map(|serving| Self::new(serving, invalidation_owner))
    }
    pub fn preflight_home_retirement(
        &self,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<(), WorthQueryHomeRetirementDenial> {
        self.serving
            .as_ref()
            .expect("only serving source preflights")
            .preflight_home_retirement(request)?;
        let mut storage = self.retiring.try_lock().map_err(|_| {
            WorthQueryHomeRetirementDenial::Busy(
                crate::domain_computation::primary_graph::WorthQueryHomeRetirementOwner::RelationalSource,
            )
        })?;
        if storage.is_none() {
            let funding = request
                .reserve_retained_memory(std::mem::size_of::<SourceRetirementBacking>() as u64)
                .map_err(WorthQueryHomeRetirementDenial::Execution)?;
            *storage = Some(PreparedSourceRetirement {
                backing: Box::new(SourceRetirementBacking { original: None }),
                _funding: funding,
            });
        }
        Ok(())
    }
    pub fn retain_live(&self) -> WorthQueryRelationalSourceOwner {
        self.serving
            .as_ref()
            .expect("only serving graph issues source aliases")
            .clone()
    }
    pub fn advance_retirement(
        &mut self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
        native: &RelationalRuntime,
    ) -> Result<
        super::super::WorthQueryOperationHomeRetirementProgress,
        WorthQueryHomeRetirementDenial,
    > {
        let storage = self
            .retiring
            .get_mut()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut()
            .expect("original source storage was prepaid before World seal");
        if let Some(serving) = self.serving.take() {
            storage.backing.original = Some(serving.into_home_retirement());
        }
        let progress = storage
            .backing
            .original
            .as_mut()
            .expect("same original source retirement")
            .advance(request, native)
            .map_err(WorthQueryHomeRetirementDenial::from)?;
        if progress == super::super::WorthQueryOperationHomeRetirementProgress::Complete {
            self.invalidation_owner.release_home_retirement_marks()?;
        }
        Ok(progress)
    }
}
impl Clone for PrimaryGraphSourceCustody {
    fn clone(&self) -> Self {
        Self::new(
            self.retain_live(),
            std::sync::Arc::clone(&self.invalidation_owner),
        )
    }
}
impl std::ops::Deref for PrimaryGraphSourceCustody {
    type Target = WorthQueryRelationalSourceOwner;
    fn deref(&self) -> &Self::Target {
        self.serving
            .as_ref()
            .expect("retired Query exposes no serving graph")
    }
}
impl std::ops::DerefMut for PrimaryGraphSourceCustody {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.serving
            .as_mut()
            .expect("retired Query exposes no serving graph")
    }
}

impl WorthQueryPrimaryGraph {
    pub(crate) fn advance_home_retirement(
        &mut self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
        native: &RelationalRuntime,
    ) -> Result<
        super::super::WorthQueryOperationHomeRetirementProgress,
        WorthQueryHomeRetirementDenial,
    > {
        release_output_lineage_for_home_retirement(&self.output_lineage)?;
        self.source_owner.advance_retirement(request, native)
    }

    pub(crate) fn preflight_home_retirement(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<(), WorthQueryHomeRetirementDenial> {
        self.source_owner.preflight_home_retirement(request)
    }
}

impl super::WorthQueryPrimaryGraphIntegrationHandle {
    pub fn preflight_home_retirement(
        &self,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<(), WorthQueryHomeRetirementDenial> {
        self.source_owner.preflight_home_retirement(request)
    }

    pub fn advance_home_retirement(
        &mut self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
        native: &RelationalRuntime,
    ) -> Result<
        super::super::WorthQueryOperationHomeRetirementProgress,
        WorthQueryHomeRetirementDenial,
    > {
        release_output_lineage_for_home_retirement(&self.output_lineage)?;
        self.source_owner.advance_retirement(request, native)
    }
}

fn release_output_lineage_for_home_retirement(
    output_lineage: &Mutex<super::super::output_lineage::WorthQueryApplicationOutputLineage>,
) -> Result<(), WorthQueryHomeRetirementDenial> {
    let released = {
        let mut lineage = output_lineage.try_lock().map_err(|_| {
            WorthQueryHomeRetirementDenial::Busy(
                crate::domain_computation::primary_graph::WorthQueryHomeRetirementOwner::RelationalSource,
            )
        })?;
        std::mem::take(&mut *lineage)
    };
    drop(released);
    Ok(())
}
