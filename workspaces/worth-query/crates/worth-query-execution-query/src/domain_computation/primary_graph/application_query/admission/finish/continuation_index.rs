use worth_query_admission::facade::application_query::WorthQueryApplicationQueryLane;
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_execution_lineage::facade::ports::PrimaryGraphInternalPort as _;
use worth_query_installation::facade::WorthQueryInstalledApplicationQuery;
use worth_relational::facade::indexes::DerivedIndexId;

use super::super::denial::denial;
use crate::domain_computation::primary_graph::{
    application_query::{
        WorthQueryApplicationQueryAdmissionDenial, WorthQueryApplicationQueryAdmissionDenialKind,
        WorthQueryApplicationQueryControls,
    },
    WorthQueryPrimaryGraph,
};

pub(super) fn continuation_index_id<Schema, Query, Parameters, QueryResult, Scope>(
    query: &WorthQueryInstalledApplicationQuery<Schema, Query, Parameters, QueryResult, Scope>,
    controls: &WorthQueryApplicationQueryControls<'_, Schema>,
    graph: &WorthQueryPrimaryGraph,
) -> Result<Option<DerivedIndexId>, WorthQueryApplicationQueryAdmissionDenial>
where
    Schema: ApplicationSchema,
{
    if controls.lane() != WorthQueryApplicationQueryLane::Continuation {
        return Ok(None);
    }
    query
        .continuation()
        .and_then(|contract| graph.layout_ref().continuation_ordering_index_id(contract))
        .ok_or_else(|| {
            denial(
                WorthQueryApplicationQueryAdmissionDenialKind::RuntimeSupportUnavailable,
                query.name(),
            )
        })
        .map(Some)
}
