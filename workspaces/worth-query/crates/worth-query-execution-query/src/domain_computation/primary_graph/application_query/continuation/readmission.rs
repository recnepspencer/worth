use crate::domain_computation::primary_graph::application_query::WorthQueryApplicationQueryAdmissionDenial;
use crate::domain_computation::primary_graph::application_query::WorthQueryApplicationQueryAdmissionDenialKind;
use worth_query_execution_runtime::facade::ports::ProductObservationLeaseInternalPort as _;

fn denial(
    kind: WorthQueryApplicationQueryAdmissionDenialKind,
    subject: impl Into<String>,
) -> WorthQueryApplicationQueryAdmissionDenial {
    WorthQueryApplicationQueryAdmissionDenial::new(kind, subject)
}

mod coordination;
