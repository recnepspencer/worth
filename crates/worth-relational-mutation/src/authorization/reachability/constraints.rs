//! Memoized constraint evaluation for single-pass subject reachability.
use std::collections::BTreeSet;

use crate::authorization::admission::ObservationResult;
use crate::authorization::path_evaluation::admitted::state::{Context, State, Witness};
use crate::authorization::{
    RelationalAuthorizationObservationAdmission, RelationalAuthorizationPathPlan,
};

use super::memo::{single_step, ReachabilityMemo};

impl ReachabilityMemo {
    pub(super) fn apply_constraints<A: RelationalAuthorizationObservationAdmission>(
        &mut self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        context: &Context<'_, '_>,
        path: &RelationalAuthorizationPathPlan,
        ordinal: usize,
        frontier: &mut BTreeSet<Witness>,
        state: &mut State<'_, A>,
    ) -> ObservationResult<(), A> {
        self.apply_predicates(execution, context, path, ordinal, frontier, state)?;
        self.apply_field_constraints(execution, context, path, ordinal, frontier, state)?;
        for anchor in path
            .entity_anchors()
            .iter()
            .filter(|anchor| anchor.traversal_ordinal() == ordinal)
        {
            frontier.retain(|witness| witness.current() == anchor.entity());
        }
        self.apply_related_and_exact(execution, context, path, ordinal, frontier, state)
    }

    fn apply_predicates<A: RelationalAuthorizationObservationAdmission>(
        &mut self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        context: &Context<'_, '_>,
        path: &RelationalAuthorizationPathPlan,
        ordinal: usize,
        frontier: &mut BTreeSet<Witness>,
        state: &mut State<'_, A>,
    ) -> ObservationResult<(), A> {
        for predicate in path
            .predicates()
            .iter()
            .filter(|predicate| predicate.traversal_ordinal() == ordinal)
        {
            let mut retained = BTreeSet::new();
            for witness in std::mem::take(frontier) {
                let observed = self.observe_field(
                    execution,
                    context,
                    witness.current(),
                    predicate.entity_kind(),
                    predicate.field(),
                    state,
                )?;
                if observed.as_ref().is_some_and(|value| predicate.matches(value)) {
                    retained.insert(witness);
                }
            }
            *frontier = retained;
        }
        Ok(())
    }

    fn apply_field_constraints<A: RelationalAuthorizationObservationAdmission>(
        &mut self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        context: &Context<'_, '_>,
        path: &RelationalAuthorizationPathPlan,
        ordinal: usize,
        frontier: &mut BTreeSet<Witness>,
        state: &mut State<'_, A>,
    ) -> ObservationResult<(), A> {
        for constraint in path.field_constraints().iter().filter(|constraint| {
            constraint
                .left()
                .traversal_ordinal()
                .max(constraint.right().traversal_ordinal())
                == ordinal
        }) {
            let mut retained = BTreeSet::new();
            for witness in std::mem::take(frontier) {
                let (Some(left_entity), Some(right_entity)) = (
                    witness.entity_at(constraint.left().traversal_ordinal()),
                    witness.entity_at(constraint.right().traversal_ordinal()),
                ) else {
                    continue;
                };
                let left = self.observe_field(
                    execution,
                    context,
                    left_entity,
                    constraint.left().entity_kind(),
                    constraint.left().field(),
                    state,
                )?;
                let right = self.observe_field(
                    execution,
                    context,
                    right_entity,
                    constraint.right().entity_kind(),
                    constraint.right().field(),
                    state,
                )?;
                if let Some((left, right)) = left.zip(right) {
                    if constraint.matches(&left, &right) {
                        retained.insert(witness);
                    }
                }
            }
            *frontier = retained;
        }
        Ok(())
    }

    fn apply_related_and_exact<A: RelationalAuthorizationObservationAdmission>(
        &mut self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        context: &Context<'_, '_>,
        path: &RelationalAuthorizationPathPlan,
        ordinal: usize,
        frontier: &mut BTreeSet<Witness>,
        state: &mut State<'_, A>,
    ) -> ObservationResult<(), A> {
        for related in path
            .related_entities()
            .iter()
            .filter(|related| related.traversal_ordinal() == ordinal)
        {
            let single = single_step(related.traversal());
            let mut retained = BTreeSet::new();
            for witness in std::mem::take(frontier) {
                let neighbors =
                    self.live_neighbors(execution, context, witness.current(), &single, state)?;
                if neighbors.binary_search(&related.entity()).is_ok() {
                    retained.insert(witness);
                }
            }
            *frontier = retained;
        }
        for exact in path
            .exact_adjacencies()
            .iter()
            .filter(|exact| exact.traversal_ordinal() == ordinal)
        {
            let single = single_step(exact.traversal());
            let mut retained = BTreeSet::new();
            for witness in std::mem::take(frontier) {
                let neighbors =
                    self.live_neighbors(execution, context, witness.current(), &single, state)?;
                if neighbors.as_slice() == exact.expected_entities() {
                    retained.insert(witness);
                }
            }
            *frontier = retained;
        }
        Ok(())
    }
}
