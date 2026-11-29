//! Retained heaps behind an attempt denial, including nested authority causes.
use super::{AttemptDenialCause, WorthQueryApplicationAttemptDenial};
use worth_execution::ChargedBytes;
impl ChargedBytes for WorthQueryApplicationAttemptDenial {
    fn additional_charged_bytes(&self) -> u64 {
        (self.subject.capacity() as u64).saturating_add(
            self.cause()
                .map_or(0, ChargedBytes::additional_charged_bytes),
        )
    }
}

impl ChargedBytes for AttemptDenialCause {
    fn additional_charged_bytes(&self) -> u64 {
        match self {
            AttemptDenialCause::ManagedIndex(cause) => cause.additional_charged_bytes(),
            AttemptDenialCause::UnobservedWrite(cause) => (std::mem::size_of_val(cause.as_ref()) as u64)
                .saturating_add(cause.owned_allocation_capacity_bytes() as u64),
            AttemptDenialCause::SourceDisclosureParameters(cause)=>(std::mem::size_of_val(cause.as_ref()) as u64).saturating_add(cause.owned_allocation_capacity_bytes() as u64),
            AttemptDenialCause::IndexedLookup(_) => std::mem::size_of::<
                worth_relational::facade::indexes::BoundedEntityFieldLookupDenial,
            >() as u64,
            AttemptDenialCause::OutputObservation(cause) => (std::mem::size_of_val(cause.as_ref()) as u64).saturating_add(
                match cause.as_ref() {
                    crate::domain_computation::primary_graph::invariant_projection::ConsumedOutputVerificationStop::ManagedIndex(cause) => cause.additional_charged_bytes(),
                    _ => 0,
                }),
            AttemptDenialCause::RetainedInput(cause) =>
                (std::mem::size_of_val(cause.as_ref()) as u64)
                    .saturating_add(cause.retained_heap_bytes() as u64),
            AttemptDenialCause::None => 0,
            AttemptDenialCause::ApprovalEncoding(cause) => std::mem::size_of_val(cause.0.as_ref()) as u64,
            // A naming refusal holds short owned diagnostics only.
            AttemptDenialCause::PersistentName(cause) => std::mem::size_of_val(cause.as_ref()) as u64,
            AttemptDenialCause::KeyedEntity(keyed) => (std::mem::size_of_val(keyed.as_ref()) as u64)
                .saturating_add(keyed.entity().len() as u64)
                .saturating_add(keyed.field().len() as u64),
            // Native query stops contain only inline reports, identities and enums.
            AttemptDenialCause::NativeQueryRead(_) => std::mem::size_of::<
                worth_relational::facade::runtime::QueryReadExecutionStop,
            >() as u64,
            AttemptDenialCause::RetainedSource(_) => {
                std::mem::size_of::<super::super::retained_decision_facts::StoreDenial>() as u64
            }
            AttemptDenialCause::Allocation(_) => {
                std::mem::size_of::<worth_execution::ExecutionAllocationDenial>() as u64
            }
            AttemptDenialCause::RequestAuthority(cause) => cause.additional_charged_bytes(),
            AttemptDenialCause::Expression(cause) => {
                use worth_foundational::expression_api::ExpressionDenialDetail as Detail;
                let text = match cause.detail() {
                    Detail::UnknownBinding(text)
                    | Detail::AmbiguousBinding(text)
                    | Detail::MissingOperand(text) => text.capacity() as u64,
                    Detail::TypeMismatch { expected, found } => {
                        (expected.capacity() as u64).saturating_add(found.capacity() as u64)
                    }
                    Detail::FunctionContractMismatch { function, .. } => function.capacity() as u64,
                    Detail::Syntax(_)
                    | Detail::UnsupportedVersion { .. }
                    | Detail::UnsupportedFeature(_)
                    | Detail::TypeRequired(_)
                    | Detail::InvalidValue(_)
                    | Detail::AbsentValue
                    | Detail::Bounds(_)
                    | Detail::ArithmeticOverflow(_)
                    | Detail::ArithmeticDomain(_)
                    | Detail::DivisionByZero
                    | Detail::ResourceExceeded { .. } => 0,
                };
                (std::mem::size_of::<worth_foundational::expression_api::ExpressionDenial>() as u64)
                    .saturating_add(text)
            }
        }
    }
}
