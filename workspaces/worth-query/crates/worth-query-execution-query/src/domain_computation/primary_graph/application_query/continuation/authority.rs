use std::marker::PhantomData;

use worth_foundational::facade::CanonicalDigestId;
use worth_query_admission::facade::application_query::WorthQueryApplicationParameterCanonicalArtifact;
use worth_query_installation::facade::{
    ApplicationSchemaBindingIdentity, WorthQueryInstalledApplicationQueryIdentity,
};
use worth_relational::facade::{
    identity::EntityId,
    indexes::{DerivedIndexGenerationId, DerivedIndexId, RelatedEntityOrderingBoundary},
};

/// Opaque, move-only description of the exact next application-query page.
///
/// This value retains the exact selected World product needed for owner
/// readmission. It retains no authorization or provider session. Resuming
/// consumes it and requires fresh principal, scope, parameter, controls, and
/// installed-query admission.
///
/// It cannot be copied or cloned:
///
/// Its private representation cannot be reconstructed from result values:
///
/// A continuation for one query cannot be substituted for another query:
///
/// Nor can a continuation cross its typed scope or result-shape authority:
pub struct WorthQueryApplicationQueryContinuation<Schema, Query, Parameters, QueryResult, Scope> {
    pub(crate) runtime_authority: u64,
    pub(crate) schema_binding: ApplicationSchemaBindingIdentity,
    pub(crate) query_identity: WorthQueryInstalledApplicationQueryIdentity,
    pub(crate) query_authority_identity: String,
    pub(crate) parameter_basis: WorthQueryApplicationParameterCanonicalArtifact,
    pub(crate) scope_entity_id: EntityId,
    pub(crate) continuation_contract_digest: CanonicalDigestId,
    pub(crate) graph_authority_identity: String,
    pub(crate) provider_identity: String,
    pub(crate) product: crate::basis::WorthQueryProductObservationLease,
    pub(crate) index_id: DerivedIndexId,
    pub(crate) index_generation: DerivedIndexGenerationId,
    pub(crate) boundary: RelatedEntityOrderingBoundary,
    pub(crate) page_ordinal: u64,
    pub(crate) _marker: PhantomData<fn(Parameters) -> (Schema, Query, QueryResult, Scope)>,
}

impl<Schema, Query, Parameters, QueryResult, Scope>
    WorthQueryApplicationQueryContinuation<Schema, Query, Parameters, QueryResult, Scope>
{
    pub const fn page_ordinal(&self) -> u64 {
        self.page_ordinal
    }
}

mod court_doors_for_test {
    use super::*;

    impl<Schema, Query, Parameters, QueryResult, Scope>
        WorthQueryApplicationQueryContinuation<Schema, Query, Parameters, QueryResult, Scope>
    {
        #[doc(hidden)]
        pub fn index_generation_for_test(&self) -> &DerivedIndexGenerationId {
            &self.index_generation
        }
    }

    impl<Schema, Query, Parameters, QueryResult, Scope>
        WorthQueryApplicationQueryContinuation<Schema, Query, Parameters, QueryResult, Scope>
    {
        #[doc(hidden)]
        pub fn index_id_for_test(&self) -> &DerivedIndexId {
            &self.index_id
        }
    }

    impl<Schema, Query, Parameters, QueryResult, Scope>
        WorthQueryApplicationQueryContinuation<Schema, Query, Parameters, QueryResult, Scope>
    {
        #[doc(hidden)]
        pub fn product_for_test(&self) -> &crate::basis::WorthQueryProductObservationLease {
            &self.product
        }
    }

    impl<Schema, Query, Parameters, QueryResult, Scope>
        WorthQueryApplicationQueryContinuation<Schema, Query, Parameters, QueryResult, Scope>
    {
        #[doc(hidden)]
        pub fn provider_identity_for_test(&self) -> &String {
            &self.provider_identity
        }
    }

    impl<Schema, Query, Parameters, QueryResult, Scope>
        WorthQueryApplicationQueryContinuation<Schema, Query, Parameters, QueryResult, Scope>
    {
        #[doc(hidden)]
        pub fn scope_entity_id_for_test(&self) -> &EntityId {
            &self.scope_entity_id
        }
    }

    impl<Schema, Query, Parameters, QueryResult, Scope>
        WorthQueryApplicationQueryContinuation<Schema, Query, Parameters, QueryResult, Scope>
    {
        #[doc(hidden)]
        pub fn continuation_contract_digest_mut_for_test(&mut self) -> &mut CanonicalDigestId {
            &mut self.continuation_contract_digest
        }
    }

    impl<Schema, Query, Parameters, QueryResult, Scope>
        WorthQueryApplicationQueryContinuation<Schema, Query, Parameters, QueryResult, Scope>
    {
        #[doc(hidden)]
        pub fn product_mut_for_test(
            &mut self,
        ) -> &mut crate::basis::WorthQueryProductObservationLease {
            &mut self.product
        }
    }

    impl<Schema, Query, Parameters, QueryResult, Scope>
        WorthQueryApplicationQueryContinuation<Schema, Query, Parameters, QueryResult, Scope>
    {
        #[doc(hidden)]
        pub fn product_into_for_test(self) -> crate::basis::WorthQueryProductObservationLease {
            self.product
        }
    }

    impl<Schema, Query, Parameters, QueryResult, Scope>
        WorthQueryApplicationQueryContinuation<Schema, Query, Parameters, QueryResult, Scope>
    {
        #[doc(hidden)]
        pub fn provider_identity_mut_for_test(&mut self) -> &mut String {
            &mut self.provider_identity
        }
    }
}
