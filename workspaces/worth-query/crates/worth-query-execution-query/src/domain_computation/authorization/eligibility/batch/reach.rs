//! Cached governed subject-reach resolution and narrow field decoding for
//! batch scope eligibility and branch-pruned list scoping.

use std::collections::BTreeSet;
use std::sync::Arc;

use worth_query_execution_attempt::facade::ports::AuthenticatedPrincipalInternalPort as _;

use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;

use worth_relational::facade::identity::EntityId;

use crate::domain_computation::primary_graph::resolution::WorthQueryCandidatePrincipalRefusal;

pub(super) enum ResolvedAsker {
    Admitted(EntityId),
    Refused(WorthQueryCandidatePrincipalRefusal),
}

pub(super) struct GovernedReach {
    pub(super) base: Arc<BTreeSet<EntityId>>,
    pub(super) ceilings: Vec<(EntityId, Arc<BTreeSet<EntityId>>)>,
    pub(super) reused_cache: bool,
    pub(super) principal: EntityId,
}

impl GovernedReach {
    pub(super) fn allows_scope(&self, scope: EntityId) -> bool {
        self.ceilings.iter().all(|(judged, scopes)| {
            scopes.contains(if scope == self.principal {
                judged
            } else {
                &scope
            })
        })
    }
}

mod coordination;
