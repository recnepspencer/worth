use worth_execution::ExecutionAllocationDenial;
use worth_query_declaration::facade::application_schema::ApplicationValueEncodeDenial;
use worth_query_execution_contracts::facade::WorthQueryAdvancementDenial;

/// Capture refusal before original builder fields or workflow authority transfer.
#[derive(Debug)]
pub enum WorthQueryOperationInputCaptureDenial {
    Execution(WorthQueryAdvancementDenial),
    Allocation(ExecutionAllocationDenial),
    Encoding(ApplicationValueEncodeDenial),
}

impl WorthQueryOperationInputCaptureDenial {
    /// The value encoding refusal, including an application `validate` reason.
    pub const fn encoding(&self) -> Option<&ApplicationValueEncodeDenial> {
        match self {
            Self::Encoding(cause) => Some(cause),
            Self::Execution(_) | Self::Allocation(_) => None,
        }
    }

    /// Preserves the allocation owner's request cause separately from physical refusal.
    pub fn execution_stop(&self) -> Option<WorthQueryAdvancementDenial> {
        match self {
            Self::Execution(cause) => Some(*cause),
            Self::Allocation(cause) => match cause.classify() {
                worth_execution::ExecutionAllocationDenialClass::Request(cause) => Some(
                    crate::domain_computation::primary_graph::application_contribution::execution_denial::advancement_scope_stop(cause),
                ),
                worth_execution::ExecutionAllocationDenialClass::Physical(_) => None,
            },
            Self::Encoding(_) => None,
        }
    }
}

worth_query_admission::query_denial_report!(
    WorthQueryOperationInputCaptureDenial, "query.operation.capture", "The operation input could not be captured.",
    match {
        Self::Execution(cause) => (from cause),
        Self::Allocation(cause) => (from cause),
        Self::Encoding(_) => (InvalidInput),
    }
);
