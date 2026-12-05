//! Preflight and live memory admission for bounded codec buffers.
use std::sync::Arc;

use worth_execution::{ExecutionAllocationPolicy, MemoryLimitLevel};

use super::FactDecodeDenial;
use crate::domain_computation::primary_graph::application_attempt::{
    fact::payload::CodecPayloadReservation, retained_decision_facts::StorageControl,
};

impl CodecPayloadReservation {
    pub fn admit(
        control: StorageControl<'_, '_>,
        bytes: usize,
    ) -> Result<Arc<Self>, FactDecodeDenial> {
        control.check_live().map_err(FactDecodeDenial::Retention)?;
        let quote = u64::try_from(bytes).map_err(|_| {
            FactDecodeDenial::Retention(
                worth_query_execution_contracts::facade::StoreDenial::Representability,
            )
        })?;
        let held = match control.policy() {
            ExecutionAllocationPolicy::SystemAllocation => None,
            ExecutionAllocationPolicy::Execution(lease) => Some(lease.reserve_memory(quote).map_err(|cause| {
use worth_relational::facade::transactions::RelationalExecutionDenialCause as Native;
                FactDecodeDenial::Execution(match cause {
                    worth_execution::MemoryLimitDenial::CounterOverflow { .. } => Native::ChargedBytesOverflow,
                    worth_execution::MemoryLimitDenial::Capacity { requested, admitted, level } => match level {
                        MemoryLimitLevel::Policy { ancestor } => Native::PolicyMemoryExhausted { requested, admitted, ancestor },
                        MemoryLimitLevel::Process => Native::ProcessMemoryExhausted { requested, admitted },
                        MemoryLimitLevel::Declared => Native::DeclaredMemoryExhausted { requested, admitted },
                    },
                })
            })?),
        };
        control.check_live().map_err(FactDecodeDenial::Retention)?;
        Ok(Arc::new(Self { _funding: held }))
    }
}
