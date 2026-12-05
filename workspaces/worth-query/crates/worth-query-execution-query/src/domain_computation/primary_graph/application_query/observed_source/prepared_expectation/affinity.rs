use super::*;
use worth_query_execution_lineage::facade::ports::ObservedSourceInternalPort as _;

use worth_query_execution_lineage::facade::ports::SourceExpectationDenialInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;

pub fn parameter_denial(
    subject: &str,
    denial: worth_query_admission::facade::application_query::WorthQueryApplicationQueryParameterDenial,
) -> WorthQuerySourceExpectationDenial {
    use worth_query_admission::facade::application_query::WorthQueryApplicationQueryParameterDenialKind as Kind;
    WorthQuerySourceExpectationDenial::from_kind_and_subject(
        match denial.kind() {
            Kind::CanonicalEntryBudgetExceeded | Kind::CanonicalEncodedByteBudgetExceeded => {
                WorthQuerySourceExpectationDenialKind::WorkBudgetExceeded
            }
            _ => WorthQuerySourceExpectationDenialKind::SourceContractMismatch,
        },
        subject,
    )
}

mod coordination;
