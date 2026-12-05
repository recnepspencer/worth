//! Per-runtime reuse of reviewed application-query graph work.
//!
//! For one installed primary-graph runtime, `review_application_query_graph_work`
//! depends purely on `(query_identity, lane, maximum_result_count,
//! parameters_identity)` and the immutable installed graph layout. Caching
//! admitted reviews (bounded at 64 entries per runtime; denials are never
//! remembered) avoids repeating `derive_graph_read_access_requirements`,
//! `primary_graph_support_inventory`, `select_installed_graph_obligations`, and
//! `review_graph_read_access` on every warm query while still minting a fresh
//! capacity-reserved `WorthQueryAdmittedGraphWorkPlan` per call.
use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};
use worth_foundational_identities::facade::CanonicalDigestId;
use worth_query_admission::facade::application_query::WorthQueryApplicationQueryLane;
use worth_query_admission::integration::WorthQueryReviewedApplicationQueryGraphWork;
use worth_query_installation::facade::{
    WorthQueryInstalledApplicationQueryIdentity, WorthQueryInstalledGraphObligationSetIdentity,
};
use worth_relational::facade::indexes::DerivedIndexId;

const MAX_REVIEWED_QUERY_WORK_ENTRIES: usize = 64;

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
struct ReviewedWorkKey {
    query: [u8; 32],
    lane: u8,
    maximum_result_count: usize,
    parameters: [u8; 32],
}

impl ReviewedWorkKey {
    fn new(
        query: &WorthQueryInstalledApplicationQueryIdentity,
        lane: WorthQueryApplicationQueryLane,
        maximum_result_count: usize,
        parameters: &CanonicalDigestId,
    ) -> Self {
        let lane = match lane {
            WorthQueryApplicationQueryLane::OneShot => 0,
            WorthQueryApplicationQueryLane::Continuation => 1,
            WorthQueryApplicationQueryLane::Live => 2,
            WorthQueryApplicationQueryLane::Historical => 3,
            WorthQueryApplicationQueryLane::Preview => 4,
        };
        Self {
            query: *query.as_bytes(),
            lane,
            maximum_result_count,
            parameters: *parameters.bytes(),
        }
    }
}

/// Zero-allocation cloneable reviewed graph work entry (backed by `Arc` inside
/// `WorthQuerySelectedGraphObligations` and `WorthQueryGraphReadPlanReview`).
#[derive(Clone)]
pub struct CachedReviewedQueryWork {
    pub work: WorthQueryReviewedApplicationQueryGraphWork,
    pub obligation_identity: WorthQueryInstalledGraphObligationSetIdentity,
    pub continuation_index_id: Option<DerivedIndexId>,
}

/// Per-runtime bounded cache of admitted reviewed graph work.
#[derive(Default)]
pub struct ReviewedQueryGraphWorkReuse {
    entries: Mutex<BTreeMap<ReviewedWorkKey, CachedReviewedQueryWork>>,
}

impl ReviewedQueryGraphWorkReuse {
    /// O(log cached_queries) lookup without rebuilding requirement or support rows.
    pub fn get(
        &self,
        query: &WorthQueryInstalledApplicationQueryIdentity,
        lane: WorthQueryApplicationQueryLane,
        maximum_result_count: usize,
        parameters: &CanonicalDigestId,
    ) -> Option<CachedReviewedQueryWork> {
        let key = ReviewedWorkKey::new(query, lane, maximum_result_count, parameters);
        self.entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&key)
            .cloned()
    }

    /// Remembers an admitted (denial-free) reviewed graph work plan.
    pub fn remember(
        &self,
        query: &WorthQueryInstalledApplicationQueryIdentity,
        lane: WorthQueryApplicationQueryLane,
        maximum_result_count: usize,
        parameters: &CanonicalDigestId,
        entry: CachedReviewedQueryWork,
    ) {
        if entry.work.review().denial().is_some() {
            return;
        }
        let key = ReviewedWorkKey::new(query, lane, maximum_result_count, parameters);
        let mut map = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        if map.len() >= MAX_REVIEWED_QUERY_WORK_ENTRIES && !map.contains_key(&key) {
            return;
        }
        map.entry(key).or_insert(entry);
    }
}
