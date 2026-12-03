//! Backing storage for disclosed query source observations and terminal
//! receipts: eager for ordinary queries, deferred (`OnceLock`) for standing
//! warm point reads so hot callers that only read `rows()` pay zero source or
//! receipt heap allocations while every inspection API remains identical.
use std::sync::Arc;

use super::super::warm_point_read::{
    DeferredStandingObservation, StandingPointReadDeferred, StandingPointReadReceiptSummary,
};
use super::super::{
    WorthQueryApplicationQueryAccessReceipt, WorthQueryObservedResultSet, WorthQueryObservedSource,
};
use super::WorthQueryApplicationQueryRequestAffinity;

pub(super) enum DisclosedBacking<Query> {
    Eager {
        observed_sources: Vec<WorthQueryObservedSource<Query>>,
        result_set_observation: Option<WorthQueryObservedResultSet<Query>>,
        request_affinity: Option<WorthQueryApplicationQueryRequestAffinity>,
        receipt: WorthQueryApplicationQueryAccessReceipt,
    },
    StandingPointRead(Arc<StandingPointReadDeferred<Query>>),
}

impl<Query> DisclosedBacking<Query> {
    pub(super) fn observed_sources(&self) -> &[WorthQueryObservedSource<Query>] {
        match self {
            Self::Eager {
                observed_sources, ..
            } => observed_sources,
            Self::StandingPointRead(deferred) => &deferred.materialize().observed_sources,
        }
    }

    pub(super) fn result_set_observation(&self) -> Option<&WorthQueryObservedResultSet<Query>> {
        match self {
            Self::Eager {
                result_set_observation,
                ..
            } => result_set_observation.as_ref(),
            Self::StandingPointRead(deferred) => Some(&deferred.materialize().result_set_observation),
        }
    }

    pub(super) fn into_result_set_observation(self) -> Option<WorthQueryObservedResultSet<Query>> {
        match self {
            Self::Eager {
                result_set_observation,
                ..
            } => result_set_observation,
            Self::StandingPointRead(deferred) => {
                Some(deferred.materialize().result_set_observation.clone())
            }
        }
    }

    pub(super) fn receipt(&self) -> &WorthQueryApplicationQueryAccessReceipt {
        match self {
            Self::Eager { receipt, .. } => receipt,
            Self::StandingPointRead(deferred) => &deferred.materialize().receipt,
        }
    }

    pub(super) fn standing_receipt_summary(
        &self,
    ) -> Option<(
        StandingPointReadReceiptSummary,
        Arc<dyn DeferredStandingObservation>,
    )>
    where
        Query: 'static,
    {
        match self {
            Self::Eager { .. } => None,
            Self::StandingPointRead(deferred) => Some((
                deferred.summary(),
                Arc::clone(deferred) as Arc<dyn DeferredStandingObservation>,
            )),
        }
    }

    pub(super) fn into_parts(
        self,
    ) -> (
        Vec<WorthQueryObservedSource<Query>>,
        Option<WorthQueryApplicationQueryRequestAffinity>,
        WorthQueryApplicationQueryAccessReceipt,
    ) {
        match self {
            Self::Eager {
                observed_sources,
                request_affinity,
                receipt,
                ..
            } => (observed_sources, request_affinity, receipt),
            Self::StandingPointRead(deferred) => {
                let materialized = deferred.materialize();
                (
                    materialized.observed_sources.clone(),
                    Some(materialized.request_affinity.clone()),
                    materialized.receipt.clone(),
                )
            }
        }
    }
}
