use super::*;

worth_query_admission::query_denial_report!(RuntimeHomeRetirementDenial, denial => {
    use worth_query_admission::query_denial_description as description;
    match denial {
        Self::Busy(..) => description!(
            "query.runtime.runtime_home_retirement.busy",
            Conflict,
            "Runtime home retirement: busy.",
        ),
        Self::Unsupported(..) => description!(
            "query.runtime.runtime_home_retirement.unsupported",
            InvalidInput,
            "Runtime home retirement: unsupported.",
        ),
        Self::NativeAlias(..) => description!(
            "query.runtime.runtime_home_retirement.native_alias",
            InvalidInput,
            "Runtime home retirement: native alias.",
        ),
        Self::NativeObservation(..) => description!(
            "query.runtime.runtime_home_retirement.native_observation",
            InvalidInput,
            "Runtime home retirement: native observation.",
        ),
        Self::BridgeBasis(..) => description!(
            "query.runtime.runtime_home_retirement.bridge_basis",
            InvalidInput,
            "Runtime home retirement: bridge basis.",
        ),
        Self::CanonicalSubscription(..) => description!(
            "query.runtime.runtime_home_retirement.canonical_subscription",
            InvalidInput,
            "Runtime home retirement: canonical subscription.",
        ),
        Self::Bridge(cause) => description!(
            "query.runtime.runtime_home_retirement.bridge",
            from cause,
            "Runtime home retirement: bridge.",
        ),
        Self::Publication(..) => description!(
            "query.runtime.runtime_home_retirement.publication",
            InvalidInput,
            "Runtime home retirement: publication.",
        ),
        Self::Execution(cause) => description!(
            "query.runtime.runtime_home_retirement.execution",
            from cause,
            "Runtime home retirement: execution.",
        ),
    }
});

impl std::error::Error for RuntimeHomeRetirementDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Bridge(cause) => Some(cause),
            Self::Execution(cause) => Some(cause),
            Self::Busy(..)
            | Self::Unsupported(..)
            | Self::NativeAlias(..)
            | Self::NativeObservation(..)
            | Self::BridgeBasis(..)
            | Self::CanonicalSubscription(..)
            | Self::Publication(..) => None,
        }
    }
}

worth_query_admission::query_denial_report!(OpaquePrerequisiteDenial, _denial => worth_query_admission::query_denial_description!("query.runtime.opaque_prerequisite", InvalidInput, "Opaque prerequisite denied."));

impl std::error::Error for OpaquePrerequisiteDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        None
    }
}
