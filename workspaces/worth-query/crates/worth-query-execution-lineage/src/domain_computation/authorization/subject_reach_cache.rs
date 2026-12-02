//! Bounded, ephemeral per-scope incrementally invalidated cache for
//! single-pass `subject_reachable` sets.
//!
//! Entries are never trusted by age: a cached reach set is reused only when
//! the selected snapshot is identical, or when `CommitTouchSpan` proves every
//! commit since it was observed touched zero entities, relations, adjacency
//! lists, or fields in its captured dependency footprint.
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use worth_execution::ExecutionRequest;
use worth_relational::facade::authorization::{
    RelationalAuthorizationEvaluationMode, RelationalAuthorizationSubjectReach,
    RelationalAuthorizationTraversalDirection,
};
use worth_relational::facade::history::CommitId;
use worth_relational::facade::identity::EntityId;
use worth_relational::facade::publication::{CommitTouchSpan, CommitTouchSpanVerdict};
use worth_relational::facade::runtime::RelationalRuntime;
use worth_relational::facade::snapshots::SnapshotHandle;
use worth_runtime_bridge::facade::BridgeAuthorizationCorrespondenceIdentity;

use crate::domain_computation::primary_graph::application_attempt::WorthQueryApplicationAdjacencyDirection;
use crate::domain_computation::primary_graph::invariant_projection::read_basis::{
    CapturedReadFootprint, ReadFootprintRecorder,
};

const DEFAULT_CACHE_CAPACITY: usize = 512;
const MAXIMUM_JUDGED_COMMITS: usize = 256;

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct SubjectReachCacheKey {
    pub correspondence: BridgeAuthorizationCorrespondenceIdentity,
    pub branch: Arc<str>,
    pub principal: EntityId,
}

#[derive(Clone)]
pub struct CachedSubjectReach {
    pub version_id: u64,
    pub commit_id: Option<CommitId>,
    pub footprint: Arc<CapturedReadFootprint>,
    pub scopes: Arc<BTreeSet<EntityId>>,
    pub short_circuited_empty: bool,
    pub evaluation_mode: RelationalAuthorizationEvaluationMode,
}

struct Slot {
    used: u64,
    entry: Arc<CachedSubjectReach>,
}

#[derive(Default)]
struct CacheState {
    clock: u64,
    slots: BTreeMap<SubjectReachCacheKey, Slot>,
    recency: BTreeMap<u64, SubjectReachCacheKey>,
}

impl CacheState {
    fn tick(&mut self) -> u64 {
        self.clock += 1;
        self.clock
    }

    fn touch(&mut self, key: &SubjectReachCacheKey) -> Option<Arc<CachedSubjectReach>> {
        let used = self.tick();
        let (key, slot) = self.slots.get_key_value(key)?;
        let (key, previous) = (key.clone(), slot.used);
        self.recency.remove(&previous);
        self.recency.insert(used, key.clone());
        let slot = self.slots.get_mut(&key)?;
        slot.used = used;
        Some(Arc::clone(&slot.entry))
    }

    fn insert(&mut self, key: SubjectReachCacheKey, entry: Arc<CachedSubjectReach>, cap: usize) {
        let used = self.tick();
        if let Some(previous) = self.slots.insert(key.clone(), Slot { used, entry }) {
            self.recency.remove(&previous.used);
        }
        self.recency.insert(used, key);
        while self.slots.len() > cap {
            if let Some((_, evicted)) = self.recency.pop_first() {
                self.slots.remove(&evicted);
            } else {
                break;
            }
        }
    }
}

/// Resolved subject reachability for one `(policy, branch, principal)` basis.
#[derive(Clone)]
pub struct ResolvedSubjectReach {
    pub scopes: Arc<BTreeSet<EntityId>>,
    pub short_circuited_empty: bool,
    pub evaluation_mode: RelationalAuthorizationEvaluationMode,
    pub reused_cache: bool,
}

/// Ephemeral per-Home cache of subject reach sets, invalidated per-scope from
/// exact committed touches with zero global invalidation contention.
pub struct SubjectReachCache {
    capacity: usize,
    state: Mutex<CacheState>,
}

impl Default for SubjectReachCache {
    fn default() -> Self {
        Self::new(DEFAULT_CACHE_CAPACITY)
    }
}

impl SubjectReachCache {
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            state: Mutex::default(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, CacheState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Probes the cache at `(snapshot, commit_id)`. Returns `Some` only when
    /// the cached reach set is proven untouched up to `commit_id`.
    ///
    /// Complexity: O(log capacity) on same-snapshot hit; O(log capacity + touches
    /// since kept * log footprint) across intervening unrelated commits.
    pub fn probe(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        relational: &RelationalRuntime,
        key: &SubjectReachCacheKey,
        snapshot: &SnapshotHandle,
        current_commit_id: Option<CommitId>,
    ) -> Option<ResolvedSubjectReach> {
        let kept = self.lock().touch(key)?;
        let current_version = snapshot.version_id().as_u64();
        if kept.version_id != current_version {
            let after = kept.commit_id?;
            let through = current_commit_id?;
            let verdict = relational
                .publication()
                .commit_touches()
                .span_verdict(
                    execution,
                    CommitTouchSpan {
                        after,
                        through,
                        maximum_commits: MAXIMUM_JUDGED_COMMITS,
                        intersects: &|touch| kept.footprint.intersects(touch),
                    },
                )
                .ok()?;
            if verdict != CommitTouchSpanVerdict::Untouched {
                return None;
            }
            self.advance(key, &kept, current_version, current_commit_id);
        }
        Some(ResolvedSubjectReach {
            scopes: Arc::clone(&kept.scopes),
            short_circuited_empty: kept.short_circuited_empty,
            evaluation_mode: kept.evaluation_mode,
            reused_cache: true,
        })
    }

    fn advance(
        &self,
        key: &SubjectReachCacheKey,
        proved: &Arc<CachedSubjectReach>,
        version_id: u64,
        commit_id: Option<CommitId>,
    ) {
        let mut state = self.lock();
        if let Some(slot) = state.slots.get_mut(key) {
            if Arc::ptr_eq(&slot.entry, proved) {
                slot.entry = Arc::new(CachedSubjectReach {
                    version_id,
                    commit_id,
                    footprint: Arc::clone(&proved.footprint),
                    scopes: Arc::clone(&proved.scopes),
                    short_circuited_empty: proved.short_circuited_empty,
                    evaluation_mode: proved.evaluation_mode,
                });
            }
        }
    }

    /// Inserts a freshly computed subject reach set when its exact dependency
    /// footprint fits within the tracker bound.
    pub fn insert(
        &self,
        key: SubjectReachCacheKey,
        reach: &RelationalAuthorizationSubjectReach,
        commit_id: Option<CommitId>,
    ) -> ResolvedSubjectReach {
        let scopes = Arc::new(reach.scopes().clone());
        let short_circuited_empty = reach.short_circuited_empty();
        let evaluation_mode = reach.evaluation_mode();
        if let Some(footprint) = build_footprint(reach) {
            let entry = Arc::new(CachedSubjectReach {
                version_id: reach.snapshot().version_id().as_u64(),
                commit_id,
                footprint: Arc::new(footprint),
                scopes: Arc::clone(&scopes),
                short_circuited_empty,
                evaluation_mode,
            });
            self.lock().insert(key, entry, self.capacity);
        }
        ResolvedSubjectReach {
            scopes,
            short_circuited_empty,
            evaluation_mode,
            reused_cache: false,
        }
    }
}

fn build_footprint(reach: &RelationalAuthorizationSubjectReach) -> Option<CapturedReadFootprint> {
    let recorder = ReadFootprintRecorder::default();
    let deps = reach.dependencies();
    for &entity in &deps.entities {
        recorder.entity(entity);
    }
    for &relation in &deps.relations {
        recorder.relation(relation);
    }
    for adj in &deps.adjacency_lists {
        let direction = match adj.direction() {
            RelationalAuthorizationTraversalDirection::Forward => {
                WorthQueryApplicationAdjacencyDirection::Outgoing
            }
            RelationalAuthorizationTraversalDirection::Reverse => {
                WorthQueryApplicationAdjacencyDirection::Incoming
            }
        };
        recorder.adjacency(adj.entity(), adj.relation_kind(), direction);
    }
    for (entity, field) in &deps.fields {
        recorder.field(*entity, field);
    }
    recorder.finish()
}
