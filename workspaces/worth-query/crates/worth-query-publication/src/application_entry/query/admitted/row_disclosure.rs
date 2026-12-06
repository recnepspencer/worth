//! A directly requested root has the same refusal when absent or withheld.
use super::WorthQueryApplicationRequestQueryDenial;
use worth_query_execution::facade::primary_graph::{
    WorthQueryEntityResolutionDenial, WorthQueryEntityResolutionDenialKind as Kind,
    WorthQueryEntityResolutionRefusalKind as Refusal,
};
use worth_query_installation::facade::WorthQueryInstalledGraphReadContract;

pub(super) fn disclosed_query_scope(graph: &WorthQueryInstalledGraphReadContract, scope_entity: &str) -> bool {
    graph.requires_row_audience()
        && graph.root_entity() == scope_entity
        && graph.managed_index_selection().is_none()
}

pub(super) fn unavailable_query_root() -> WorthQueryApplicationRequestQueryDenial {
    WorthQueryApplicationRequestQueryDenial::ScopeResolution(
        WorthQueryEntityResolutionDenial::new(Kind::Refused(Refusal::UnknownEntity), "query root"),
    )
}
