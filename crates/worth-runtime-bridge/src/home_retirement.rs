//! Retain configuration while consuming each authentic Native source alias.
mod correspondence;
use crate::{
    adapter::InvalidationSink,
    diagnostics::BridgeDiagnosticsFacade,
    facade::RuntimeBridge,
    mapping::{FrozenAspectMappingRegistry, FrozenMappingRegistry},
    policy::BridgeRuntimePolicy,
    relational_source::{RetiredRuntimeBridgeRelationalSource, RuntimeBridgeRelationalSource},
    source::AdmittedSourceRegistry,
};
pub use correspondence::RetiringWorldCorrespondence;
use std::sync::Arc;
use worth_execution::ExecutionRequest;
use worth_relational::facade::{
    change_source::RelationalRuntimeHandleAliasRetirementDenial, runtime::RelationalRuntime,
};

#[derive(Debug)]
pub enum BridgeHomeRetirementDenial {
    Busy,
    Unsupported,
    ForeignOwner,
    NativeAlias(RelationalRuntimeHandleAliasRetirementDenial),
    Execution(worth_execution::WorkCeilingDenial),
    Signal(worth_signal::facade::runtime::SignalOwnerStopDenial),
    AuthoredSignal(Box<worth_signal::facade::durability::SignalAuthoredHomeStopDenial>),
}
#[derive(Debug, Copy, Clone, Eq, PartialEq)]
pub enum BridgeHomeRetirementProgress {
    Advanced,
    Complete,
}

/// Same original source payload and position through interruption.
pub struct RetiringRuntimeBridge {
    sources: [HomeBridgeSource; 4],
    cursor: usize,
    _allocation: RetiredBridgeConfiguration,
}
pub struct RetiredRuntimeBridge {
    _custody: RetiringRuntimeBridge,
}
enum HomeBridgeSource {
    Attached(Arc<RuntimeBridgeRelationalSource>),
    Source(RuntimeBridgeRelationalSource),
    Retired {
        _original: RetiredRuntimeBridgeRelationalSource,
    },
    LocalShareReleased,
}
struct RetiredBridgeConfiguration {
    _policy: BridgeRuntimePolicy,
    _diagnostics: BridgeDiagnosticsFacade,
    _profile: Option<crate::input::envelope::BridgeAuthoritativeSourceProfile>,
    _sink: Option<Arc<dyn InvalidationSink>>,
    _sources: AdmittedSourceRegistry,
    _mappings: FrozenMappingRegistry,
    _aspects: FrozenAspectMappingRegistry,
    _signal_key: u64,
    _signal: crate::signal_runtime::BridgeSignalRuntimeCustody,
    _lowering: worth_signal::facade::SignalAspectLoweringOwner,
    _reservations: Arc<crate::execution_basis::BridgeExecutionBasisReservationRegistry>,
    _correspondences: crate::correspondence::SharedCorrespondenceAllocationRegistry,
    _dependencies: crate::correspondence::AdmittedSemanticDependencyRegistry,
}

impl RuntimeBridge {
    pub fn preflight_home_retirement(
        &self,
        native: &RelationalRuntime,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<(), BridgeHomeRetirementDenial> {
        self.prepare_home_retirement_sources(native, request)
            .map(drop)
    }

    fn prepare_home_retirement_sources(
        &self,
        native: &RelationalRuntime,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<[HomeBridgeSource; 4], BridgeHomeRetirementDenial> {
        request
            .consult()
            .map_err(BridgeHomeRetirementDenial::Execution)?;
        if self.snapshot_reader_pool.is_some() || self.writeback_authority.is_some() {
            return Err(BridgeHomeRetirementDenial::Unsupported);
        }
        let sources = self.retirement_sources()?;
        for source in &sources {
            if let HomeBridgeSource::Attached(source) = source {
                source
                    .preflight_alias_retirement(native)
                    .map_err(BridgeHomeRetirementDenial::NativeAlias)?;
            }
        }
        Ok(sources)
    }

    fn retirement_sources(&self) -> Result<[HomeBridgeSource; 4], BridgeHomeRetirementDenial> {
        use HomeBridgeSource::{Attached, LocalShareReleased};
        let required = |source: Option<Arc<RuntimeBridgeRelationalSource>>| {
            source
                .map(Attached)
                .ok_or(BridgeHomeRetirementDenial::Unsupported)
        };
        Ok([
            required(self.committed_patch_source.clone().native_attachment())?,
            required(self.relational_source())?,
            self.truth_branch_head_source
                .as_ref()
                .map(|source| required(source.clone().native_attachment()))
                .transpose()?
                .unwrap_or(LocalShareReleased),
            self.source_adapter
                .as_ref()
                .map(|source| required(source.clone().native_attachment()))
                .transpose()?
                .unwrap_or(LocalShareReleased),
        ])
    }

    /// Preflight precedes extraction; a refusal returns this original Bridge.
    /// All supplier payloads remain in the same retired allocation until reclaim.
    pub fn into_home_retirement(
        self,
        native: &RelationalRuntime,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<RetiringRuntimeBridge, (Self, BridgeHomeRetirementDenial)> {
        let sources = match self.prepare_home_retirement_sources(native, request) {
            Ok(sources) => sources,
            Err(cause) => return Err((self, cause)),
        };
        let Self {
            policy,
            diagnostics,
            committed_patch_source,
            authoritative_source_profile,
            snapshot_read_source,
            snapshot_reader_pool,
            signal_sink,
            truth_branch_head_source,
            writeback_authority,
            committed_writebacks: _,
            source_registry,
            source_adapter,
            mapping_registry,
            aspect_registry,
            live_subscriptions,
            signal_runtime_key,
            signal_runtime_custody,
            idle_request_lanes,
            signal_aspect_lowering_owner,
            execution_basis_reservations,
            correspondence_allocations,
            semantic_dependency_registry,
        } = self;
        // Idle request-lane Signal states reference no Home source.
        drop((live_subscriptions, idle_request_lanes));
        drop((
            committed_patch_source,
            snapshot_read_source,
            truth_branch_head_source,
            source_adapter,
        ));
        // Preflight establishes these contain no unknown operational payload.
        drop((snapshot_reader_pool, writeback_authority));
        Ok(RetiringRuntimeBridge {
            sources,
            cursor: 0,
            _allocation: RetiredBridgeConfiguration {
                _policy: policy,
                _diagnostics: diagnostics,
                _profile: authoritative_source_profile,
                _sink: signal_sink,
                _sources: source_registry,
                _mappings: mapping_registry,
                _aspects: aspect_registry,
                _signal_key: signal_runtime_key,
                _signal: signal_runtime_custody,
                _lowering: signal_aspect_lowering_owner,
                _reservations: execution_basis_reservations,
                _correspondences: correspondence_allocations,
                _dependencies: semantic_dependency_registry,
            },
        })
    }
}

impl RetiringRuntimeBridge {
    pub fn advance(
        &mut self,
        request: &ExecutionRequest<'_, '_>,
        native: &RelationalRuntime,
    ) -> Result<BridgeHomeRetirementProgress, BridgeHomeRetirementDenial> {
        use BridgeHomeRetirementProgress as Progress;
        if self.cursor == self.sources.len() {
            return Ok(Progress::Complete);
        }
        request
            .consult()
            .map_err(BridgeHomeRetirementDenial::Execution)?;
        let slot = &mut self.sources[self.cursor];
        match slot {
            HomeBridgeSource::Retired { .. } | HomeBridgeSource::LocalShareReleased => {
                self.cursor += 1;
            }
            HomeBridgeSource::Attached(source) => {
                source
                    .preflight_alias_retirement(native)
                    .map_err(BridgeHomeRetirementDenial::NativeAlias)?;
                let HomeBridgeSource::Attached(source) =
                    std::mem::replace(slot, HomeBridgeSource::LocalShareReleased)
                else {
                    unreachable!()
                };
                if let Some(source) = Arc::into_inner(source) {
                    *slot = HomeBridgeSource::Source(source);
                }
            }
            HomeBridgeSource::Source(_) => {
                let HomeBridgeSource::Source(source) =
                    std::mem::replace(slot, HomeBridgeSource::LocalShareReleased)
                else {
                    unreachable!()
                };
                match source.try_retire_alias_for_request(request, native) {
                    Ok(retired) => *slot = HomeBridgeSource::Retired { _original: retired },
                    Err((source, cause)) => {
                        *slot = HomeBridgeSource::Source(source);
                        return Err(BridgeHomeRetirementDenial::NativeAlias(cause));
                    }
                }
            }
        }
        Ok(Progress::Advanced)
    }
    pub fn into_retired(self) -> Result<RetiredRuntimeBridge, Self> {
        if self.cursor == self.sources.len() {
            Ok(RetiredRuntimeBridge { _custody: self })
        } else {
            Err(self)
        }
    }
}
impl RetiredRuntimeBridge {
    pub fn reclaim(self) {
        drop(self);
    }
}

#[cfg(test)]
#[path = "home_retirement_inline_type_budget.rs"]
pub(crate) mod inline_type_budget;

mod denial_report;
