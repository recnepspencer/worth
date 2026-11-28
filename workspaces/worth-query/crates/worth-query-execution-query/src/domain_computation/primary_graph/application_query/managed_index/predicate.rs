//! Inverse predicate algebra; topology and retained membership belong to Query.
mod probe;
mod root;
use super::{
    WorthQueryManagedIndexControl as Control, WorthQueryManagedIndexProbeValue as Probe,
    WorthQueryManagedIndexProvider, WorthQueryManagedIndexProviderStop as Stop,
    WorthQueryManagedIndexSourceRow as Row,
};
pub use probe::RetainedPredicateProbe;
pub use root::TypedPredicateFactory;
pub use root::{PredicateFactory, PredicateRoot};
use std::cmp::Ordering;
use worth_query_declaration::facade::{
    application_query::ApplicationManagedIndexBinding, application_schema::ApplicationSchema,
};
pub use worth_query_execution_attempt::facade::ports::WatchSlot;

pub use worth_relational::facade::indexes::PredicateSummary as WorthQueryManagedIndexPredicateSummary;

/// Optional inverse routing for the same actual installed forward provider.
/// Query owns the immutable admitted probes, their strict order, reachable
/// topology, extrema and slots. Providers can prune only a supplied enclosure;
/// Query applies matches_source itself before recording any reachable receiver.
pub trait WorthQueryManagedIndexPredicateProvider<S, I>:
    WorthQueryManagedIndexProvider<S, I>
where
    S: ApplicationSchema,
    I: ApplicationManagedIndexBinding<S>,
{
    type PredicateSummary: WorthQueryManagedIndexPredicateSummary;

    fn compare_probes(
        &self,
        a: &Probe<S, I>,
        b: &Probe<S, I>,
        control: &Control<'_>,
    ) -> Result<Ordering, Stop<Self::Denial>>;

    fn predicate_summary(
        &self,
        probe: &Probe<S, I>,
        control: &Control<'_>,
    ) -> Result<Self::PredicateSummary, Stop<Self::Denial>>;

    fn predicate_region_may_match(
        &self,
        summary: &Self::PredicateSummary,
        extrema: [&Probe<S, I>; 2],
        row: Row<'_, S, I>,
        control: &Control<'_>,
    ) -> Result<bool, Stop<Self::Denial>>;
}
