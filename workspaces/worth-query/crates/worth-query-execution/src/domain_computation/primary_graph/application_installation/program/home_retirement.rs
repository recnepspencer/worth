//! Move original Query custody only after its real World has sealed admission.
use super::{
    program_runtime::WorthQueryProgramRuntimeBacking, WorthQueryProgramApplicationRuntime,
};
use crate::domain_computation::primary_graph::{
    application_runtime::RetiringPrimaryGraphRuntime, WorthQueryHomeRetirementDenial as Denial,
    WorthQueryHomeRetirementOwner as Owner, WorthQueryOperationHomeRetirementProgress as Progress,
};
use std::sync::Arc;
use worth_execution::{ExecutionMemoryReservation, ExecutionRequest};
use worth_query_execution_query::facade::ports::ApplicationRuntimeCoreInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductRuntimeInternalPort as _;
use worth_query_installation::facade::ApplicationSchema;
use worth_runtime_world::facade::{
    RuntimeWorldCloseDenial, RuntimeWorldCloseReport, RuntimeWorldServiceDenial,
};

/// No Clone or live accessor can introduce an alias after original preflight.
pub struct WorthQueryPreparedHomeQuery<Schema, Program> {
    query: WorthQueryProgramApplicationRuntime<Schema, Program>,
    state: Box<dyn HomeQueryRetirementBacking<Schema, Program>>,
    funding: Option<ExecutionMemoryReservation>,
}

/// Actual stopped owner; neither a refusal nor retry recreates Query service.
pub struct WorthQueryRetiringHomeQuery<Schema, Program> {
    state: Box<dyn HomeQueryRetirementBacking<Schema, Program>>,
    _funding: Option<ExecutionMemoryReservation>,
}

struct HomeQueryRetirementState<Schema, Program> {
    runtime: Option<RetiringPrimaryGraphRuntime<Schema>>,
    _backing: Option<Arc<WorthQueryProgramRuntimeBacking<Schema, Program>>>,
    retired_home_maintenance: Option<Arc<dyn std::any::Any + Send + Sync>>,
}

/// The prepared allocation carries its concrete owner into reclaim custody.
trait HomeQueryRetirementBacking<Schema, Program>: Send + Sync {
    fn state_mut(&mut self) -> &mut HomeQueryRetirementState<Schema, Program>;
    fn into_retired(self: Box<Self>) -> Box<dyn std::any::Any + Send + Sync>;
}

impl<Schema: 'static, Program: 'static> HomeQueryRetirementBacking<Schema, Program>
    for HomeQueryRetirementState<Schema, Program>
{
    fn state_mut(&mut self) -> &mut HomeQueryRetirementState<Schema, Program> {
        self
    }

    fn into_retired(self: Box<Self>) -> Box<dyn std::any::Any + Send + Sync> {
        self
    }
}

pub enum WorthQueryHomeRetirementAdvance<Schema, Program> {
    Advanced(WorthQueryRetiringHomeQuery<Schema, Program>),
    Complete(WorthQueryRetiredHomeQuery),
}

/// Retains the original inert payload after actual operational retirement.
/// Its destruction belongs to explicit unbudgeted reclaim or abandonment.
pub struct WorthQueryRetiredHomeQuery {
    _payload: Box<dyn std::any::Any + Send + Sync>,
    _funding: Option<ExecutionMemoryReservation>,
}

impl WorthQueryRetiredHomeQuery {
    pub fn reclaim(self) {
        drop(self);
    }
}

impl<Schema, Program> WorthQueryProgramApplicationRuntime<Schema, Program> {
    #[doc(hidden)]
    pub fn flush_pending_coupled_outputs(
        &self,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<(), crate::domain_computation::primary_graph::WorthQueryOutputDemandDenial> {
        self.runtime().inner.flush_pending_coupled_outputs(request)
    }

    #[doc(hidden)]
    pub fn retain_coupled_output_records_from_receipt(
        &self,
        request: &ExecutionRequest<'_, '_>,
        receipt: &crate::domain_computation::primary_graph::WorthQueryApplicationCommitReceipt,
    ) -> Result<(), crate::domain_computation::primary_graph::WorthQueryOutputDemandDenial> {
        self.runtime()
            .inner
            .retain_coupled_output_records_from_receipt(request, receipt)
    }
}

impl<Schema: ApplicationSchema, Program> WorthQueryProgramApplicationRuntime<Schema, Program> {
    #[doc(hidden)]
    pub fn preflight_memory_world_close(
        &self,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<(), RuntimeWorldServiceDenial<RuntimeWorldCloseDenial>> {
        self.runtime()
            .inner
            .runtime
            .product_runtime_ref()
            .owner_ref()
            .preflight_memory_close(request)
            .expect("a Memory Home owns its World")
    }
}

impl<Schema: ApplicationSchema, Program: 'static>
    WorthQueryProgramApplicationRuntime<Schema, Program>
{
    #[doc(hidden)]
    pub fn prepare_memory_home_retirement(
        self,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<WorthQueryPreparedHomeQuery<Schema, Program>, (Self, Denial)> {
        self.prepare_query_retirement(request, false)
    }

    #[doc(hidden)]
    pub fn prepare_home_retirement(
        self,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<WorthQueryPreparedHomeQuery<Schema, Program>, (Self, Denial)> {
        self.prepare_query_retirement(request, true)
    }

    fn prepare_query_retirement(
        mut self,
        request: &ExecutionRequest<'_, '_>,
        directory: bool,
    ) -> Result<WorthQueryPreparedHomeQuery<Schema, Program>, (Self, Denial)> {
        let admitted = request
            .run_native_completion(|_| {
                request.consult().map_err(Denial::Execution)?;
                let backing =
                    Arc::get_mut(&mut self.backing).ok_or(Denial::Busy(Owner::ProgramRuntime))?;
                // The exact future erased allocation is funded before any hook or seal.
                let funding = request
                    .reserve_retained_memory(std::mem::size_of::<
                        HomeQueryRetirementState<Schema, Program>,
                    >() as u64)
                    .map_err(Denial::Execution)?;
                if directory {
                    backing.runtime_mut().preflight_home_retirement(request)?;
                }
                Ok(funding)
            })
            .map(|(admitted, _)| admitted)
            .unwrap_or_else(|cause| Err(Denial::Execution(cause)));
        match admitted {
            Ok(funding) => Ok(WorthQueryPreparedHomeQuery {
                query: self,
                state: Box::new(HomeQueryRetirementState {
                    runtime: None,
                    _backing: None,
                    retired_home_maintenance: None,
                }),
                funding,
            }),
            Err(cause) => Err((self, cause)),
        }
    }
}

impl<Schema: ApplicationSchema, Program: 'static> WorthQueryPreparedHomeQuery<Schema, Program> {
    #[doc(hidden)]
    pub fn begin_memory_world_close(
        &self,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<(), RuntimeWorldServiceDenial<RuntimeWorldCloseDenial>> {
        self.query
            .runtime()
            .inner
            .runtime
            .product_runtime_ref()
            .owner_ref()
            .begin_memory_close(request)
            .expect("a Memory Home owns its World")
    }

    #[doc(hidden)]
    pub fn finish_memory_world_close(
        self,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<
        (RuntimeWorldCloseReport, WorthQueryRetiredHomeQuery),
        (Self, RuntimeWorldServiceDenial<RuntimeWorldCloseDenial>),
    > {
        let outcome = self
            .query
            .runtime()
            .inner
            .runtime
            .product_runtime_ref()
            .owner_ref()
            .close_memory_world(request)
            .expect("a Memory Home owns its World");
        match outcome {
            Ok(report) => {
                let mut retiring = self.begin_after_world_seal();
                // The memory runtime's component allocations follow the
                // already closed World into explicit reclaim custody.
                Ok((
                    report,
                    WorthQueryRetiredHomeQuery {
                        _payload: retiring.state.into_retired(),
                        _funding: retiring._funding.take(),
                    },
                ))
            }
            Err(cause) => Err((self, cause)),
        }
    }
}

impl<Schema: ApplicationSchema, Program> WorthQueryPreparedHomeQuery<Schema, Program> {
    /// Pre-seal refusal returns the same Query with its original Some runtime
    /// and restores any coupled-completion receipts detached during preflight.
    pub fn resume(mut self) -> WorthQueryProgramApplicationRuntime<Schema, Program> {
        if let Some(backing) = Arc::get_mut(&mut self.query.backing) {
            backing
                .runtime_mut()
                .restore_after_refused_home_retirement();
        }
        self.query
    }

    /// Closed to the Host's actual successful World-seal handoff.
    #[doc(hidden)]
    pub fn begin_after_world_seal(mut self) -> WorthQueryRetiringHomeQuery<Schema, Program> {
        let runtime = Arc::get_mut(&mut self.query.backing)
            .expect("prepared original Query cannot acquire a new alias")
            .runtime
            .take()
            .expect("only this consuming phase extracts the original runtime");
        let state = self.state.state_mut();
        state.runtime = Some(runtime.into_home_retirement());
        state._backing = Some(self.query.backing);
        WorthQueryRetiringHomeQuery {
            state: self.state,
            _funding: self.funding,
        }
    }
}

impl<Schema: ApplicationSchema, Program: 'static> WorthQueryRetiringHomeQuery<Schema, Program> {
    /// Closed Host handoff of its original maintenance capability after seal.
    #[doc(hidden)]
    pub fn retire_home_maintenance<Cause>(
        &mut self,
        retire: impl FnOnce(&mut dyn crate::domain_computation::execution_runtime::product_world::WorthQueryHomeMaintenance) -> Result<(), Cause>,
    ) -> Result<Result<(), Cause>, Denial> {
        let state = self.state.state_mut();
        let Some(original) = state
            .runtime
            .as_mut()
            .expect("sealed original runtime")
            .home_maintenance_mut()
        else {
            return Ok(Ok(()));
        };
        let original = Arc::get_mut(original).ok_or(Denial::Busy(Owner::HomeMaintenance))?;
        let result = retire(original);
        if result.is_ok() {
            state.retired_home_maintenance = state
                .runtime
                .as_mut()
                .expect("sealed original runtime")
                .take_home_maintenance()
                .map(|original| original as Arc<dyn std::any::Any + Send + Sync>);
        }
        Ok(result)
    }
    pub fn advance(
        mut self,
        request: &ExecutionRequest<'_, '_>,
        native: &worth_relational::facade::runtime::RelationalRuntime,
        bridge_owner: &std::sync::Arc<
            worth_runtime_bridge::facade::BridgeReadmittedAuthoredAssembly,
        >,
    ) -> Result<WorthQueryHomeRetirementAdvance<Schema, Program>, (Self, Denial)> {
        // Every original owner consults this same request. Retirement opens no
        // fresh execution scope after the close checkpoint exhausts memory.
        let advanced = self
            .state
            .state_mut()
            .runtime
            .as_mut()
            .expect("sealed original runtime")
            .advance(request, native, &crate::domain_computation::primary_graph::managed_bridge::conditional_owner::ConditionalOwner::authored(std::sync::Arc::clone(bridge_owner)));
        match advanced {
            Ok(Progress::Advanced) => Ok(WorthQueryHomeRetirementAdvance::Advanced(self)),
            Ok(Progress::Complete) => Ok(WorthQueryHomeRetirementAdvance::Complete(
                WorthQueryRetiredHomeQuery {
                    _payload: self.state.into_retired(),
                    _funding: self._funding,
                },
            )),
            Err(cause) => Err((self, cause)),
        }
    }
}
