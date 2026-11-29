use crate::domain_computation::primary_graph::application_query::{
    WorthQueryApplicationBasisIdentity, WorthQueryApplicationOutputDemandSource,
    WorthQueryObservedSource,
};

/// Original native evidence retained by one disclosed application query.
///
/// Construction uses the completed source owner's pairing, rather than
/// accepting a receipt and an independently supplied source. The original
/// parameters, scope selector and source meaning remain owner-retained. This
/// includes the exact compiled binding when the query had a bound issuer;
/// an unbound query never acquires a binding from matching query identity.
/// The shared parameter capsule retains this interpretation once per invocation.
/// It retains no native snapshot or read permission; inspection must freshly
/// admit the installed binding, principal, scope and disclosure.
#[derive(Clone)]
pub struct WorthQueryApplicationQueryObservation {
    pub(crate) source: WorthQueryObservedSource<()>,
    pub(crate) basis: WorthQueryApplicationBasisIdentity,
    pub(crate) result_count: usize,
}

impl WorthQueryApplicationQueryObservation {
    /// Native generations used to evaluate retained relation payload predicates.
    pub fn relation_field_index_generations(
        &self,
    ) -> impl Iterator<Item = worth_relational::facade::indexes::DerivedIndexGenerationId> + '_
    {
        self.source.relation_field_index_generations()
    }

    pub(in crate::domain_computation::primary_graph) fn from_disclosed_source<
        Query,
        QueryResult,
    >(
        completed: &WorthQueryApplicationOutputDemandSource<Query, QueryResult>,
    ) -> Option<Self> {
        let source = completed.result_set_observation()?.source().retyped();
        Some(Self {
            source,
            basis: completed.receipt().basis_identity().clone(),
            result_count: completed.receipt().result_count(),
        })
    }

    /// Releases this receipt's retained input and source evidence. It performs
    /// no query, source operation or native retention traversal.
    pub fn close(self) {
        drop(self);
    }
}

impl PartialEq for WorthQueryApplicationQueryObservation {
    fn eq(&self, other: &Self) -> bool {
        self.basis == other.basis
            && self.result_count == other.result_count
            && self.source.idempotency_identity() == other.source.idempotency_identity()
    }
}

impl Eq for WorthQueryApplicationQueryObservation {}

impl std::fmt::Debug for WorthQueryApplicationQueryObservation {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("WorthQueryApplicationQueryObservation")
            .finish_non_exhaustive()
    }
}

mod court_doors_for_test {
    use super::*;

    impl WorthQueryApplicationQueryObservation {
        #[doc(hidden)]
        pub fn source_for_test(&self) -> &WorthQueryObservedSource<()> {
            &self.source
        }
    }
}

/// Crate-boundary port for `WorthQueryApplicationQueryObservation` consumed by
/// `worth-query-execution`. Never exported on `worth-query-execution::facade`
/// or Host.
pub trait ApplicationQueryObservationInternalPort: Sized {
    fn from_parts(
        source: WorthQueryObservedSource<()>,
        basis: WorthQueryApplicationBasisIdentity,
        result_count: usize,
    ) -> Self;
    fn source(&self) -> &WorthQueryObservedSource<()>;
    fn basis(&self) -> &WorthQueryApplicationBasisIdentity;
    fn result_count(&self) -> usize;
}

impl ApplicationQueryObservationInternalPort for WorthQueryApplicationQueryObservation {
    fn from_parts(
        source: WorthQueryObservedSource<()>,
        basis: WorthQueryApplicationBasisIdentity,
        result_count: usize,
    ) -> Self {
        Self {
            source,
            basis,
            result_count,
        }
    }

    fn source(&self) -> &WorthQueryObservedSource<()> {
        &self.source
    }

    fn basis(&self) -> &WorthQueryApplicationBasisIdentity {
        &self.basis
    }

    fn result_count(&self) -> usize {
        self.result_count
    }
}
