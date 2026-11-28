use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError, Weak};

use worth_signal::facade::runtime::{
    ObservationNotice, ObservationReadContext, ObservationTrigger,
};
use worth_signal::facade::{
    Aspect, AspectMask, AspectVersion, EvaluationContext, NodeId, ObservationHandle,
    ObservationListener, ObservationPolicy, PartitionSubscription, ScopePath, SignalError,
    SignalGraph,
};

use crate::signal_runtime::BridgeSignalRuntimeCustody;

use super::{window::DeliveryWindow, BridgeLiveDeliveryCause};

/// A node issued by the Bridge's installed recipe binding.
#[derive(Debug, Clone)]
pub struct BridgeLiveSignalTarget {
    pub(super) owner: u64,
    pub(super) node: NodeId,
    selection: Option<Selection>,
}

#[derive(Debug, Clone)]
struct Selection {
    partition: Option<PartitionSubscription>,
    aspects: AspectMask,
}

impl BridgeLiveSignalTarget {
    /// Selects the live Signal node of a request admitted by an ordinary Bridge.
    /// The subscription engine verifies the issuing Bridge owner before observing.
    pub fn from_request(
        request: &crate::facade::AdmittedBridgeAsyncRequestIdentity,
    ) -> Option<Self> {
        Some(Self {
            owner: request.local_runtime_key()?,
            node: request.lowered().live_node().node(),
            selection: None,
        })
    }

    /// Select a versioned part of this output for MeaningfulChange observation.
    /// Visited and Recomputed are node-level Signal activity.
    pub fn with_partition(mut self, partition: PartitionSubscription, aspects: AspectMask) -> Self {
        self.selection = Some(Selection {
            partition: Some(partition),
            aspects,
        });
        self
    }

    pub fn with_aspects(mut self, aspects: AspectMask) -> Self {
        self.selection = Some(Selection {
            partition: None,
            aspects,
        });
        self
    }

    pub fn with_subtree(self, path: ScopePath, aspects: AspectMask) -> Self {
        self.with_partition(PartitionSubscription::subtree(path), aspects)
    }
}

struct SelectedVersions {
    fields: Selection,
    version: OutputVersions,
}

pub(super) struct SignalListener {
    window: Weak<DeliveryWindow<BridgeLiveDeliveryCause>>,
    scoped_versions: Mutex<BTreeMap<NodeId, SelectedVersions>>,
}

impl SignalListener {
    pub(super) fn new(
        window: Weak<DeliveryWindow<BridgeLiveDeliveryCause>>,
        graph: &SignalGraph,
        policy: ObservationPolicy,
        targets: &[BridgeLiveSignalTarget],
    ) -> Result<Self, SignalError> {
        let mut scoped_versions = BTreeMap::new();
        for target in targets {
            let Some(selection) = &target.selection else {
                graph.node_aspect_version(target.node)?;
                continue;
            };
            if policy.trigger() != ObservationTrigger::MeaningfulChange
                || selection.aspects.is_empty()
                || !AspectMask::ALL.contains(selection.aspects)
            {
                return Err(SignalError::invalid_input(
                    "live Signal output selections require MeaningfulChange and a valid, nonempty aspect mask",
                ));
            }
            let version = selection.read_versions(graph, target.node)?;
            scoped_versions.insert(
                target.node,
                SelectedVersions {
                    fields: selection.clone(),
                    version,
                },
            );
        }
        Ok(Self {
            window,
            scoped_versions: Mutex::new(scoped_versions),
        })
    }
}

impl ObservationListener<(), (), (), (), ()> for SignalListener {
    fn on_observation(
        &self,
        context: ObservationReadContext<'_, (), (), (), (), ()>,
        notice: &ObservationNotice<'_>,
    ) {
        if !notice.trigger_matched() {
            return;
        }
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let mut scoped = self
            .scoped_versions
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let graph = context.graph();
        let nodes: Box<[_]> = notice
            .matched_nodes()
            .iter()
            .filter(|node| {
                scoped
                    .get_mut(node)
                    .is_none_or(|selected| selected.refresh(graph.graph(), *node))
            })
            .collect();
        drop(scoped);
        if !nodes.is_empty() {
            window.publish(BridgeLiveDeliveryCause::Signal(nodes), None);
        }
    }
}

struct OutputVersions {
    node: AspectVersion,
    scope: AspectVersion,
}

impl Selection {
    fn read_versions(
        &self,
        graph: &SignalGraph,
        node: NodeId,
    ) -> Result<OutputVersions, SignalError> {
        let version = graph.node_aspect_version(node)?;
        let scoped = match &self.partition {
            Some(scope) => {
                let aspect = Aspect::new(self.aspects.bits().trailing_zeros() as u8);
                EvaluationContext::new(graph, node, &()).read_partitioned_aspect_version(
                    node,
                    aspect,
                    scope.clone(),
                )?
            }
            None => version,
        };
        Ok(OutputVersions {
            node: version,
            scope: scoped,
        })
    }
}

impl SelectedVersions {
    fn refresh(&mut self, graph: &SignalGraph, node: NodeId) -> bool {
        let Ok(current) = self.fields.read_versions(graph, node) else {
            return false;
        };
        let prior = std::mem::replace(&mut self.version, current);
        let mut bits = self.fields.aspects.bits();
        while bits != 0 {
            let aspect = Aspect::new(bits.trailing_zeros() as u8);
            // Signal's region version can carry forward an aspect's existing
            // node stamp when a different aspect writes to the region.
            if self.version.node.get(aspect) != prior.node.get(aspect)
                && self.version.scope.get(aspect) != prior.scope.get(aspect)
            {
                return true;
            }
            bits &= bits - 1;
        }
        false
    }
}

pub(super) struct SignalRegistration {
    owner: BridgeSignalRuntimeCustody,
    handle: ObservationHandle,
}

impl SignalRegistration {
    pub(super) fn new(owner: BridgeSignalRuntimeCustody, handle: ObservationHandle) -> Self {
        Self { owner, handle }
    }
}

impl Drop for SignalRegistration {
    fn drop(&mut self) {
        self.owner.detach_live_observation(self.handle);
    }
}
