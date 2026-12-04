use worth_query_execution_contracts::facade::{
    QueryDispatchJournalDenial, WorthQueryAdvancementDenial,
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WorthQueryInboundSourceControlDenial {
    ForeignVerifier,
    Execution(WorthQueryAdvancementDenial),
    DurableStateAdmission(crate::domain_computation::execution_runtime::product_world::WorthQueryDurableStateAdmissionDenial),
    Journal(QueryDispatchJournalDenial),
}
