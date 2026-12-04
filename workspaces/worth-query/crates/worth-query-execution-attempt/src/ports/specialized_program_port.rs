//! Internal construction of inbound admission denials.

use crate::domain_computation::primary_graph::application_runtime::inbound_occurrence::WorthQueryInboundAdmissionDenial;
use worth_query_execution_contracts::facade::WorthQueryAdvancementDenial;

pub trait InboundAdmissionDenialInternalPort: Sized {
    fn advancement(cause: WorthQueryAdvancementDenial) -> Self;
}

impl InboundAdmissionDenialInternalPort for WorthQueryInboundAdmissionDenial {
    fn advancement(cause: WorthQueryAdvancementDenial) -> Self {
        Self::advancement(cause)
    }
}
