//! The keyed-entity evidence a handler stop carries, found through its
//! complete error chain so an application's own wrapper keeps it visible.
use crate::domain_computation::primary_graph::handler::outcome::HandlerExecutionDenial;
use crate::domain_computation::primary_graph::{
    WorthQueryEntityResolutionDenial, WorthQueryKeyedEntityRefusal,
};
use worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenial;

impl HandlerExecutionDenial {
    /// The missing or already-held entity key this stop names, from a
    /// `resolve_entity` miss, a unique-key collision, or an application error
    /// whose `source()` chain reaches either.
    pub fn keyed_entity(&self) -> Option<&WorthQueryKeyedEntityRefusal> {
        let mut cause: Option<&(dyn std::error::Error + 'static)> = std::error::Error::source(self);
        while let Some(current) = cause {
            if let Some(keyed) = current.downcast_ref::<WorthQueryKeyedEntityRefusal>() {
                return Some(keyed);
            }
            let named = current
                .downcast_ref::<WorthQueryEntityResolutionDenial>()
                .and_then(WorthQueryEntityResolutionDenial::keyed_entity)
                .or_else(|| {
                    current
                        .downcast_ref::<WorthQueryApplicationAttemptDenial>()
                        .and_then(WorthQueryApplicationAttemptDenial::keyed_entity)
                });
            if named.is_some() {
                return named;
            }
            cause = current.source();
        }
        None
    }
}

impl super::MutationHandlerExecutionDenial {
    /// The missing or already-held entity key a handler or attempt stop names.
    pub fn keyed_entity(&self) -> Option<&WorthQueryKeyedEntityRefusal> {
        match self {
            Self::Handler(denial) => denial.keyed_entity(),
            Self::Attempt(denial) => denial.keyed_entity(),
            _ => None,
        }
    }
}
