//! The authenticated-node decision used at each charged fork-lineage visit.
#![allow(unexpected_cfgs)]
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

macro_rules! fork_walk_step {
    ($edge:expr, $at_candidate:expr) => {
        match $edge {
            None => ForkWalkStep::Stop(false),
            Some(_) if $at_candidate => ForkWalkStep::Stop(true),
            Some(None) => ForkWalkStep::Stop(false),
            Some(Some(parent)) => ForkWalkStep::Parent(parent),
        }
    };
}

#[cfg(not(verus_keep_ghost))]
pub enum ForkWalkStep<Node> {
    Stop(bool),
    Parent(Node),
}

#[cfg(not(verus_keep_ghost))]
pub fn step<Node>(edge: Option<Option<Node>>, at_candidate: bool) -> ForkWalkStep<Node> {
    fork_walk_step!(edge, at_candidate)
}

#[cfg(verus_keep_ghost)]
verus! {
    pub enum ForkWalkStep<Node> {
        Stop(bool),
        Parent(Node),
    }

    pub fn step<Node>(edge: Option<Option<Node>>, at_candidate: bool) -> (result: ForkWalkStep<Node>)
        ensures
            match result {
                ForkWalkStep::Stop(found) =>
                    found == (edge.is_some() && at_candidate)
                    && ((!at_candidate && edge matches Some(None)) || edge.is_none() || at_candidate),
                ForkWalkStep::Parent(parent) => !at_candidate && edge == Some(Some(parent)),
            },
    {
        fork_walk_step!(edge, at_candidate)
    }
}
