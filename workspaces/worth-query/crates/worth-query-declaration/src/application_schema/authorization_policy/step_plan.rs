//! The compiled plan of one authorization step, fixed once at installation.
//!
//! The rule reads only declarations: a transitive step over a relation that
//! declares a reachability closure reads the closure; a single or universal
//! step whose read end has a small enforced degree bound reads from that end;
//! every other step chooses its end per check by the degrees the adjacency
//! table keeps. Installation lowers this plan and diagnostics shows it, so
//! the plan an operator inspects is the plan that runs. No plan changes what
//! a step reaches.
use super::{
    ApplicationAuthorizationTraversalDirection as Direction,
    ApplicationAuthorizationTraversalMode as Mode,
};
use worth_foundational::RelationCardinality;

/// The largest declared per-list degree a plan reads without probing:
/// reading that end costs at most this many edges per entity.
pub const DECLARED_DEGREE_PLAN_BOUND: u64 = 16;

/// Which end a live step reads.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum ApplicationAuthorizationReadSide {
    /// The cheaper end, per check.
    Probe,
    /// From the principal's end, along the traversal.
    Forward,
    /// From the scope's end, against the traversal.
    Backward,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum ApplicationAuthorizationStepPlan {
    /// Answered by the named maintained closure.
    Closure {
        index: String,
    },
    Live(ApplicationAuthorizationReadSide),
}

impl ApplicationAuthorizationStepPlan {
    /// Plan one step over a relation with `closure` (its declared closure
    /// name, if any) and `cardinality` (its enforced degree bounds).
    pub fn compile(
        closure: Option<&str>,
        cardinality: RelationCardinality,
        direction: Direction,
        mode: Mode,
    ) -> Self {
        use ApplicationAuthorizationReadSide as Side;
        if let Mode::Transitive { .. } = mode {
            return match closure {
                Some(index) => Self::Closure {
                    index: index.to_owned(),
                },
                None => Self::Live(Side::Probe),
            };
        }
        // Reading along the traversal visits the near end's list (bounded by
        // the per-source maximum for a forward step); reading against it
        // visits the far end's.
        let (forward, backward) = match direction {
            Direction::Forward => (cardinality.source_max, cardinality.target_max),
            Direction::Reverse => (cardinality.target_max, cardinality.source_max),
        };
        let small = |bound: Option<u64>| bound.filter(|bound| *bound <= DECLARED_DEGREE_PLAN_BOUND);
        Self::Live(match (small(forward), small(backward)) {
            (Some(near), Some(far)) if near < far => Side::Forward,
            (Some(near), Some(far)) if far < near => Side::Backward,
            (Some(_), None) => Side::Forward,
            (None, Some(_)) => Side::Backward,
            _ => Side::Probe,
        })
    }

    /// The plan as diagnostics prints it.
    pub fn describe(&self) -> String {
        match self {
            Self::Closure { index } => format!("closure:{index}"),
            Self::Live(ApplicationAuthorizationReadSide::Probe) => "live:probe".to_owned(),
            Self::Live(ApplicationAuthorizationReadSide::Forward) => "live:forward".to_owned(),
            Self::Live(ApplicationAuthorizationReadSide::Backward) => "live:backward".to_owned(),
        }
    }
}
