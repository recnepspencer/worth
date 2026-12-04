//! Read volatile samples and check sidecar eligibility against the serving graph.
use super::{SignalDurableBranchSourcePort, SignalDurableSourceDenial as Denial};
use crate::branch::{AdmittedSignalBranchBasis, SignalBranchBasisObservationDenial};
use crate::data::error::SignalError;
use crate::data::graph::SignalGraph;
use crate::data::handle::NodeId;
use crate::data::node::EvaluationCondition;
use crate::logic::transaction::{observe_volatile_input, VolatileInputValue};
use std::collections::BTreeSet;
use worth_execution::ExecutionRequest;

impl<D, I, T> SignalDurableBranchSourcePort<D, I, T>
where
    D: Copy + Ord + std::fmt::Debug + 'static,
    I: Copy + Ord + 'static,
    T: Copy + Ord + 'static,
{
    pub fn volatile_input(
        &self,
        expected: &AdmittedSignalBranchBasis,
        node: NodeId,
    ) -> Result<VolatileInputValue, Denial> {
        self.inspect_live_graph(expected, |graph| observe_volatile_input(graph, node))
    }

    /// A source or any transitive dependency on a source makes the entire
    /// result ineligible. Visit the union of the entries' upstream cones.
    pub fn overlay_nodes_are_persistable(
        &self,
        request: &ExecutionRequest<'_, '_>,
        expected: &AdmittedSignalBranchBasis,
        roots: &[NodeId],
    ) -> Result<bool, Denial> {
        self.inspect_live_graph(expected, |graph| {
            let (admitted, _) = request
                .run_native_with_checkpoint(|control| {
                    let mut nodes = roots.to_vec();
                    let mut seen = BTreeSet::new();
                    while let Some(node) = nodes.pop() {
                        if control.has_accounting() {
                            control.checkpoint(1)
                        } else {
                            control.poll()
                        }
                        .map_err(SignalError::execution_checkpoint_stopped)?;
                        if !seen.insert(node) {
                            continue;
                        }
                        if matches!(
                            graph.node_condition(node)?,
                            EvaluationCondition::VolatileInput(_)
                        ) {
                            return Ok(false);
                        }
                        nodes.extend(
                            graph
                                .dependencies_of(node)?
                                .iter()
                                .map(|edge| edge.source()),
                        );
                    }
                    Ok(true)
                })
                .map_err(SignalError::execution_scope_denied)?;
            admitted
        })
    }

    fn inspect_live_graph<R>(
        &self,
        expected: &AdmittedSignalBranchBasis,
        inspect: impl FnOnce(&SignalGraph) -> Result<R, SignalError>,
    ) -> Result<R, Denial> {
        let owner = self.owner()?;
        if !owner.basis_has_owner_affinity(expected) {
            return Err(Denial::ForeignBasis);
        }
        let admission = owner
            .admit()
            .map_err(super::super::basis_port::denial_mapping::map_basis_admission_denial)
            .map_err(Denial::Admission)?;
        let id = expected.owner_branch_id();
        let cell = owner
            .lookup_cell(&admission, id)
            .map_err(|cause| super::super::owner::basis::map_basis_registry_denial(cause, id))
            .map_err(Denial::Observation)?;
        cell.inspect_durable_source(&admission, |cell| {
            let map = |error| {
                Denial::Observation(
                    SignalBranchBasisObservationDenial::InvalidOwnerObservation { error },
                )
            };
            let observed = cell.observation().map_err(map)?;
            if observed.compare(expected.observation()).is_err() {
                return Err(Denial::DescriptorMismatch);
            }
            inspect(cell.state().graph()).map_err(map)
        })
    }
}
