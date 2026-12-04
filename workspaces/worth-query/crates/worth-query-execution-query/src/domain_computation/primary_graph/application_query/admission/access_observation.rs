pub mod freshness_denial;
use super::super::WorthQueryApplicationQueryAdmissionDenial;
use super::super::WorthQueryApplicationQueryAdmissionDenialKind;

use worth_query_installation::facade::ApplicationScalarValueBinding;

fn map_authorization_denial(
    authorization: worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenial,
) -> WorthQueryApplicationQueryAdmissionDenial {
    WorthQueryApplicationQueryAdmissionDenial::from_authorization(authorization)
}

mod coordination;
