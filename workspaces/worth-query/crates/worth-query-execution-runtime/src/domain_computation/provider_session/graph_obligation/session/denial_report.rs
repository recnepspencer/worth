use super::*;

worth_query_admission::query_denial_report!(WorthQueryManagedGraphReadDenial, denial => {
    use worth_query_admission::query_denial_description as description;
    match denial {
        Self::RequestStop(cause) => description!(
            "query.runtime.managed_graph_read.request_stop",
            from cause,
            "Managed graph read: request stop.",
        ),
        Self::SnapshotUnavailable => description!(
            "query.runtime.managed_graph_read.snapshot_unavailable",
            Unavailable,
            "Managed graph read: snapshot unavailable.",
        ),
        Self::IndexNotInstalled(..) => description!(
            "query.runtime.managed_graph_read.index_not_installed",
            Unavailable,
            "Managed graph read: index not installed.",
        ),
        Self::MutationSession => description!(
            "query.runtime.managed_graph_read.mutation_session",
            InvalidInput,
            "Managed graph read: mutation session.",
        ),
        Self::ForeignBasis => description!(
            "query.runtime.managed_graph_read.foreign_basis",
            Conflict,
            "Managed graph read: foreign basis.",
        ),
        Self::ForeignGraph => description!(
            "query.runtime.managed_graph_read.foreign_graph",
            Conflict,
            "Managed graph read: foreign graph.",
        ),
        Self::ForeignReadProof => description!(
            "query.runtime.managed_graph_read.foreign_read_proof",
            Conflict,
            "Managed graph read: foreign read proof.",
        ),
        Self::ForeignReadIntent => description!(
            "query.runtime.managed_graph_read.foreign_read_intent",
            Conflict,
            "Managed graph read: foreign read intent.",
        ),
    }
});

impl std::error::Error for WorthQueryManagedGraphReadDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::RequestStop(cause) => Some(cause),
            Self::SnapshotUnavailable
            | Self::IndexNotInstalled(_)
            | Self::MutationSession
            | Self::ForeignBasis
            | Self::ForeignGraph
            | Self::ForeignReadProof
            | Self::ForeignReadIntent => None,
        }
    }
}
