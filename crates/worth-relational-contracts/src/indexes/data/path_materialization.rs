//! The declared shape of one fully materialized authorization path.
//!
//! A path `principal -s0-> k1 -s1-> .. -sn-> scope` whose steps are single
//! relation hops or unbounded closures of a self relation. The maintained
//! index holds the closure of the path's product graph, so whether the path
//! reaches a scope from a principal is one stored pair, and every scope a
//! principal reaches is one ordered range.
use crate::identity::data::KindId;
use serde::{Deserialize, Serialize};

/// Most steps one materialized path may declare.
pub const MATERIALIZED_PATH_MAXIMUM_STEPS: usize = 16;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthorizationPathMaterializationDefinition {
    /// The entity kind every path starts from.
    pub principal_kind: KindId,
    /// The steps in path order; the first starts at `principal_kind`, each
    /// next one starts where the previous one ends.
    pub steps: Vec<MaterializedPathStep>,
    /// Most product-graph pairs the index may hold. Past it the index is over
    /// budget and readers walk the path's steps; no commit is refused.
    pub max_pairs: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MaterializedPathStep {
    pub relation_kind: KindId,
    pub direction: MaterializedStepDirection,
    /// The kind the step starts from, in path order.
    pub from_kind: KindId,
    /// The kind the step ends at, in path order.
    pub to_kind: KindId,
    pub mode: MaterializedStepMode,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MaterializedStepDirection {
    /// From a relation's source to its target.
    Forward,
    /// From a relation's target to its source.
    Reverse,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MaterializedStepMode {
    /// Exactly one relation hop.
    Single,
    /// One or more hops over a self relation (`R+`), or zero or more when
    /// `include_self` (`R*`). Unbounded: a declaring layer only opts a step in
    /// when the relation's own maintained closure caps every shortest path
    /// within the step's depth.
    Closure { include_self: bool },
}

impl AuthorizationPathMaterializationDefinition {
    /// The kind at stage `stage` (0 is the principal, `steps.len()` the scope).
    pub fn stage_kind(&self, stage: usize) -> Option<KindId> {
        match stage {
            0 => Some(self.principal_kind),
            _ => self.steps.get(stage - 1).map(|step| step.to_kind),
        }
    }

    pub fn scope_kind(&self) -> KindId {
        self.stage_kind(self.steps.len())
            .unwrap_or(self.principal_kind)
    }

    /// Steps chain kind to kind from the principal, closures stay within one
    /// kind, the path is short enough, and the ceiling admits a pair.
    pub fn is_valid(&self) -> bool {
        !self.steps.is_empty()
            && self.steps.len() <= MATERIALIZED_PATH_MAXIMUM_STEPS
            && self.max_pairs >= 1
            && self.steps.iter().enumerate().all(|(ordinal, step)| {
                self.stage_kind(ordinal) == Some(step.from_kind)
                    && (matches!(step.mode, MaterializedStepMode::Single)
                        || step.from_kind == step.to_kind)
            })
    }

    /// Every relation kind a step reads, without repeats.
    pub fn relation_kinds(&self) -> Vec<KindId> {
        let mut kinds: Vec<KindId> = self.steps.iter().map(|step| step.relation_kind).collect();
        kinds.sort_unstable();
        kinds.dedup();
        kinds
    }

    /// Every entity kind a stage holds, without repeats.
    pub fn entity_kinds(&self) -> Vec<KindId> {
        let mut kinds: Vec<KindId> = (0..=self.steps.len())
            .filter_map(|stage| self.stage_kind(stage))
            .collect();
        kinds.sort_unstable();
        kinds.dedup();
        kinds
    }
}
