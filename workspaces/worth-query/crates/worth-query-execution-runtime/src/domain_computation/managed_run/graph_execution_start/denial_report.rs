use super::*;

impl<Lane: StartLane + 'static> std::fmt::Display for GraphStartFailure<Lane> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Graph start failed.")
    }
}

impl<Lane: StartLane + 'static> std::error::Error for GraphStartFailure<Lane> {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(self.denial())
    }
}

worth_query_admission::query_denial_report!(GraphStartCause, denial => {
    use worth_query_admission::query_denial_description as description;
    match denial {
        Self::Binding(cause) => description!(
            "query.runtime.graph_start_cause.binding",
            from cause,
            "Graph start cause: binding.",
        ),
        Self::StepContract(cause) => cause.report_description(),
        Self::Artifact(cause) => description!(
            "query.runtime.graph_start_cause.artifact",
            from cause,
            "Graph start cause: artifact.",
        ),
    }
});

impl std::error::Error for GraphStartCause {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Binding(cause) => Some(cause),
            Self::Artifact(cause) => Some(cause),
            Self::StepContract(cause) => Some(cause),
        }
    }
}

worth_query_admission::query_denial_report!(
    impl [K: std::fmt::Debug + Send + Sync + 'static] GraphStartDenial<K>,
    denial => {
        use worth_query_admission::query_denial_description as describe;
        match &denial.cause {
            Some(GraphStartCause::StepContract(cause)) => cause.report_description(),
            Some(GraphStartCause::Binding(cause)) => describe!(
                "query.runtime.graph_start.binding", from cause,
                "The graph provider call could not be bound."
            ),
            Some(GraphStartCause::Artifact(cause)) => describe!(
                "query.runtime.graph_start.artifact", from cause,
                "The workflow stage could not acquire artifact authority."
            ),
            None => describe!(
                "query.runtime.graph_start", Unavailable,
                "Query could not start graph execution."
            ),
        }
    }
);

impl<K: std::fmt::Debug + Send + Sync + 'static> std::error::Error for GraphStartDenial<K> {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.cause
            .as_ref()
            .map(|cause| cause as &dyn std::error::Error)
    }
}
