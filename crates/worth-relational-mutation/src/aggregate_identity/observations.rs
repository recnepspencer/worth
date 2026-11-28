//! Successful acquisitions at the aggregate reader's actual Native boundaries.
use super::funding::{BuildResult, PlanDenial};
use worth_execution::MapKernelFailure;
use worth_relational_branch::internal_port::visibility::materialization::read_records::reader::query_execution::pinned_walk::outcome::PinnedStructuralWalkReads;

/// Native acquisitions, distinct from private work units and allocation bounds.
/// A failed probe costs work but does not acquire a record. These observations
/// grant no graph, result or execution authority.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct AggregateReadObservations {
    pub adjacency_lists: usize,
    pub entity_records: usize,
    pub relation_records: usize,
    pub aspect_states: usize,
    /// Business-source acquisitions in the requested witness traversal.
    pub source: PinnedStructuralWalkReads,
}

#[derive(Clone, Copy)]
pub(super) enum Acquisition {
    Adjacency,
    Entity,
    Relation,
    Aspect,
}

impl AggregateReadObservations {
    pub(super) fn acquired(&mut self, acquisition: Acquisition) -> BuildResult<()> {
        let count = match acquisition {
            Acquisition::Adjacency => &mut self.adjacency_lists,
            Acquisition::Entity => &mut self.entity_records,
            Acquisition::Relation => &mut self.relation_records,
            Acquisition::Aspect => &mut self.aspect_states,
        };
        increment(count)
    }
    pub(super) fn acquired_source(&mut self, acquisition: Acquisition) -> BuildResult<()> {
        let count = match acquisition {
            Acquisition::Adjacency => &mut self.source.adjacency_lists,
            Acquisition::Entity => &mut self.source.entity_records,
            Acquisition::Relation => &mut self.source.relation_records,
            Acquisition::Aspect => unreachable!("structural source acquisitions"),
        };
        increment(count)
    }
}
fn increment(count: &mut usize) -> BuildResult<()> {
    *count = count
            .checked_add(1)
            .ok_or(MapKernelFailure::Domain(PlanDenial::Execution(
                worth_relational_contracts::internal_port::execution::denial_cause::RelationalExecutionDenialCause::ResultCapacityExceeded,
            )))?;
    Ok(())
}
