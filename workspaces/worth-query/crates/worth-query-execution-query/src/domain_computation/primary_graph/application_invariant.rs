//! Domain algorithms for installed application invariants.
//!
//! Pure verdict, error, refusal, and access-denial types come from
//! `worth-query-execution-lineage`. Typed views, scope planning, and
//! `WorthQueryApplicationInvariantRule` live here.

use std::panic::{RefUnwindSafe, UnwindSafe};
use worth_query_declaration::facade::application_schema::ApplicationSchema;

pub use worth_query_execution_lineage::facade::primary_graph::application_invariant::{
    access_denial, hook_error, refusal, WorthQueryApplicationInvariantError,
    WorthQueryApplicationInvariantVerdict, WorthQueryEmptyInvariantRefusal,
    WorthQueryInvariantAccessDenial, WorthQueryInvariantAccessDenialKind,
    WorthQueryInvariantRefusalDecodeDenial,
};
pub use worth_relational::facade::runtime::CustomInvariantInterruption;
/// Why an invariant could not read the commit's persistent names at all,
/// carried by `WorthQueryInvariantNameDenial::Names`.
pub use worth_relational::facade::runtime::CustomInvariantNameReadDenial;

pub mod content_fields;
mod member_name_bytes;
mod prepared_scope;
mod program_selection;
mod read_observation;
mod registration;
mod typed_binding;
mod typed_view;

pub use super::aggregate_identity::WorthQueryAggregateIdentity;
pub use program_selection::WorthQueryProgramRuleSelection;
pub use registration::ErasedApplicationInvariantRule;
pub use typed_binding::{
    WorthQueryApplicationInvariantComponentSetBinding,
    WorthQueryApplicationInvariantDerivedRelationBinding,
    WorthQueryApplicationInvariantEntityBinding, WorthQueryApplicationInvariantFieldBinding,
    WorthQueryApplicationInvariantIncomingSumBinding,
    WorthQueryApplicationInvariantProjectedCaseBinding,
    WorthQueryApplicationInvariantProjectedDomainBinding,
    WorthQueryApplicationInvariantRelationBinding,
};
pub use typed_view::{
    WorthQueryApplicationInvariantComponent, WorthQueryApplicationInvariantComponents,
    WorthQueryApplicationInvariantContext, WorthQueryApplicationInvariantDerivedMemberRelation,
    WorthQueryApplicationInvariantDerivedOrbit, WorthQueryApplicationInvariantDerivedRelation,
    WorthQueryApplicationInvariantDerivedWalk, WorthQueryApplicationInvariantDerivedWalkStep,
    WorthQueryApplicationInvariantEntity, WorthQueryApplicationInvariantGraphComponent,
    WorthQueryApplicationInvariantGraphComponents, WorthQueryApplicationInvariantGraphMember,
    WorthQueryApplicationInvariantManagedIndexBinding, WorthQueryApplicationInvariantOrbit,
    WorthQueryApplicationInvariantReadView, WorthQueryApplicationInvariantRelation,
    WorthQueryApplicationInvariantScopePlanner, WorthQueryApplicationInvariantWalk,
    WorthQueryApplicationInvariantWalkIter, WorthQueryApplicationInvariantWalkStep,
    WorthQueryInvariantDerivedChanges, WorthQueryInvariantManagedIndexPair,
    WorthQueryInvariantManagedIndexRead, WorthQueryInvariantNameDenial,
    WorthQueryPreparedInvariantDerivedChanges, WorthQueryPreparedInvariantManagedIndex,
};

/// Supplies domain validation without supplying its own installation authority.
pub trait WorthQueryApplicationInvariantRule<Schema>:
    Send + Sync + RefUnwindSafe + UnwindSafe + 'static
where
    Schema: ApplicationSchema,
{
    type Scope: Send + Sync + 'static;
    type Refusal: 'static;
    /// The declared canonical application value codec, with a finite wire bound.
    /// Cause-free rules explicitly use `()` and `WorthQueryEmptyInvariantRefusal`.
    type RefusalBinding: worth_query_declaration::facade::application_schema::ApplicationReadableScalarValueBinding<Value = Self::Refusal>;

    /// Opt in to leased execution by checking work and admitting allocations
    /// through the original lease in both hooks.
    const USES_LEASE_BUDGET: bool = false;

    fn prepare_scope(
        &self,
        planner: &mut WorthQueryApplicationInvariantScopePlanner<'_, '_, Schema>,
    ) -> Result<Self::Scope, WorthQueryApplicationInvariantError<Self::Refusal>>;

    fn evaluate(
        &self,
        context: &WorthQueryApplicationInvariantContext<'_, '_, Schema>,
        scope: &Self::Scope,
    ) -> Result<
        WorthQueryApplicationInvariantVerdict<Self::Refusal>,
        WorthQueryApplicationInvariantError<Self::Refusal>,
    >;
}

pub use typed_view::WorthQueryInvariantFragment;
