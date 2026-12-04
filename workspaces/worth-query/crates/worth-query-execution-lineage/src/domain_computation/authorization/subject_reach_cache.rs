//! The scopes each principal reaches under each installed policy, kept per
//! home in the shared [`KeptAnswers`] store.
//!
//! A kept reach set is reused only at the commit it was read at, or when every
//! commit since touched nothing in its dependency footprint.
mod scope_index;
pub use scope_index::{ScopeKeyIndex, ScopeKeyIndexKey};

use std::collections::BTreeSet;
use std::num::NonZeroUsize;
use std::sync::Arc;

use worth_execution::ExecutionRequest;
use worth_relational::facade::authorization::{
    RelationalAuthorizationSubjectReach, RelationalAuthorizationTraversalDirection,
};
use worth_relational::facade::history::CommitId;
use worth_relational::facade::identity::EntityId;
use worth_relational::facade::runtime::RelationalRuntime;
use worth_runtime_bridge::facade::BridgeAuthorizationCorrespondenceIdentity;

use crate::domain_computation::primary_graph::application_attempt::WorthQueryApplicationAdjacencyDirection;
use crate::domain_computation::primary_graph::invariant_projection::read_basis::{
    CapturedReadFootprint, KeptAnswer, KeptAnswers, ReadFootprintRecorder,
};

const CAPACITY: NonZeroUsize = NonZeroUsize::new(512).expect("a nonzero capacity");

/// Which basis of a branch a reach set was read at.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum SubjectReachBasis {
    /// The live head, which a kept set follows across untouching commits.
    Head,
    /// A fixed earlier commit (a pinned read or a fork's origin). Its kept
    /// set never moves, so it never displaces the head's.
    Retained(Option<CommitId>),
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct SubjectReachCacheKey {
    pub correspondence: BridgeAuthorizationCorrespondenceIdentity,
    pub branch: Arc<str>,
    pub basis: SubjectReachBasis,
    pub principal: EntityId,
}

/// Subject reachability for one `(policy, branch, basis, principal)`.
#[derive(Clone)]
pub struct ResolvedSubjectReach {
    pub scopes: Arc<BTreeSet<EntityId>>,
    pub reused_cache: bool,
}

pub struct SubjectReachCache {
    answers: KeptAnswers<SubjectReachCacheKey, KeptAnswer<BTreeSet<EntityId>>>,
    ordered_keys: KeptAnswers<ScopeKeyIndexKey, KeptAnswer<ScopeKeyIndex>>,
}

impl Default for SubjectReachCache {
    fn default() -> Self {
        Self {
            answers: KeptAnswers::new(CAPACITY),
            ordered_keys: KeptAnswers::new(CAPACITY),
        }
    }
}

impl SubjectReachCache {
    /// The reach set kept under `key` when it holds at `commit_id`; otherwise
    /// `observe` reads it afresh. An untracked footprint only permits exact-basis reuse.
    pub fn resolve<E>(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        relational: &RelationalRuntime,
        key: SubjectReachCacheKey,
        commit_id: Option<CommitId>,
        observe: impl FnOnce() -> Result<RelationalAuthorizationSubjectReach, E>,
    ) -> Result<ResolvedSubjectReach, E> {
        if let Some(kept) = self.answers.probe(&key) {
            if kept.holds_at(execution, relational, commit_id) {
                if kept.basis != commit_id {
                    self.answers.advance(&key, &kept, commit_id);
                }
                return Ok(ResolvedSubjectReach {
                    scopes: Arc::clone(&kept.value),
                    reused_cache: true,
                });
            }
        }
        let reach = observe()?;
        let scopes = Arc::new(reach.scopes().clone());
        self.answers.insert(
            key,
            KeptAnswer {
                basis: commit_id,
                footprint: footprint(&reach).map(Arc::new),
                value: Arc::clone(&scopes),
            },
        );
        Ok(ResolvedSubjectReach {
            scopes,
            reused_cache: false,
        })
    }
}

fn footprint(reach: &RelationalAuthorizationSubjectReach) -> Option<CapturedReadFootprint> {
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
    for read in &deps.reachability {
        use worth_relational::facade::authorization::RelationalAuthorizationReachabilityDependency as Read;
        use worth_relational::facade::indexes::ReachabilityDirection;
        match *read {
            Read::Range {
                index,
                root,
                direction,
            } => recorder.reachability_row(index, root, direction),
            // A pair moves its source's descendant range.
            Read::Pair { index, from, .. } => {
                recorder.reachability_row(index, from, ReachabilityDirection::Descendants)
            }
        }
    }
    recorder.finish()
}
