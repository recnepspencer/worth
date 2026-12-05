//! Typed caller disclosure, publication, and requested-output progression.
use super::*;
mod own_publication;

/// What one pass of a caller over its own row answered.
pub enum CallerPass<Query, Value> {
    Answer(WorthQueryOutputDemandAdvance),
    /// The same owner successfully moved its checkpoint, without a new decision input.
    Progressed,
    /// The pass replaced a Ready that no longer proves its output with a row
    /// admitted under the disclosed source. Nothing outside this call has to
    /// happen before that row runs: its stages need the next disclosure.
    Refreshed(super::super::disclosure::ValidatedOutputDisclosure<Query, Value>),
    /// This call's own publication changed a fact its decision read. Reobserve
    /// that publication before refreshing; no outside delivery is required.
    PublishedStale(super::validated::OwnPublication),
}

/// Each pass owns authenticated source custody and any actual publication.
/// An executable edition is sealed only after final demand selection.
enum AdvancePass<Query, Value> {
    Initial,
    Refreshed(super::super::disclosure::ValidatedOutputDisclosure<Query, Value>),
    OwnPublication(super::validated::OwnPublication),
    Final(
        super::super::disclosure::ValidatedOutputDisclosure<Query, Value>,
        super::validated::OwnPublication,
    ),
    /// A completed requested chain permits one final frozen-source disclosure.
    RetryDisclosure,
}
enum AdvancePassProgress<Query, Value> {
    Answer(WorthQueryOutputDemandAdvance),
    Continue(AdvancePass<Query, Value>),
}

type Disclosed<Schema, Family> =
    crate::domain_computation::primary_graph::WorthQueryApplicationOutputDemandSource<
        FamilySourceQuery<Schema, Family>,
        FamilySourceValue<Schema, Family>,
    >;
type Observed<Schema, Family> = crate::domain_computation::primary_graph::WorthQueryObservedSource<
    FamilySourceQuery<Schema, Family>,
>;

mod coordination;
