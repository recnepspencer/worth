//! HTTP projection of Native Source preparation and its original walk refusal.
use super::*;
use worth_query_host::facade::primary_graph::{
    DerivedRelationReadDenial, ManagedIndexSourcePreparationDenial, StructuralReadError,
    StructuralWalkDenialKind,
};
pub(in crate::http::server::query_denial) fn source(
    cause: &ManagedIndexSourcePreparationDenial,
) -> BankHttpDenial {
    use ManagedIndexSourcePreparationDenial as Source;
    match cause {
        Source::Content(cause) => crate::http::server::relational_execution_denial::content(*cause),
        Source::Source(DerivedRelationReadDenial::Request(cause)) => {
            crate::http::server::relational_execution_denial::denial(*cause)
        }
        Source::Source(DerivedRelationReadDenial::Structural(cause)) => walk(*cause),
        Source::Source(DerivedRelationReadDenial::Definition(_)) | Source::Provider(_) => {
            unavailable()
        }
        Source::Publication(cause) => {
            crate::http::server::relational_execution_denial::companion(*cause)
        }
        Source::MissingParticipant
        | Source::IncompletePreparation
        | Source::RootUnavailable
        | Source::PredecessorUnavailable { .. } => unavailable(),
        Source::Registration(_) | Source::ForeignSource | Source::PublicCacheIdentityExhausted => {
            internal_denied()
        }
    }
}
pub(in crate::http::server::query_denial) fn walk(
    cause: StructuralWalkDenialKind,
) -> BankHttpDenial {
    use worth_query_host::facade::runtime::{LeaseDenial, WorkCeilingDenial};
    match cause {
        StructuralWalkDenialKind::MemoryAdmission(cause) => {
            crate::http::server::advancement_denial::request(WorkCeilingDenial::Admission(
                LeaseDenial::MemoryExhausted(cause),
            ))
        }
        StructuralWalkDenialKind::Read(StructuralReadError::OutsideDeclaredAccess) => {
            internal_denied()
        }
        StructuralWalkDenialKind::Read(StructuralReadError::RecordUnavailable) => unavailable(),
        _ => crate::http::server::operator_denial::denial(&cause),
    }
}
