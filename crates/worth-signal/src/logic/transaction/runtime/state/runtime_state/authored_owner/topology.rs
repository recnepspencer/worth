//! Share immutable authored topology across recovered branches and snapshots.
use crate::data::{
    conditional_execution::InstalledSignalConditionalContract,
    graph::{SignalGraph, SignalGraphInstallationBindings},
};
use crate::durability::{
    readmission::SignalColdDefinition, SignalDurableTierVocabulary,
    SignalOwnerReadmissionDenial as D,
};
use crate::logic::transaction::SignalRuntimeConfig;
use std::collections::{btree_map::Entry, BTreeMap};
use worth_execution::{ExecutionMemoryReservation, ExecutionRequest};
use worth_foundational::facade::SignalDefinitionTransitionReference;

struct AuthoredTopology<T: Copy + Ord> {
    graph: Box<SignalGraph>,
    config: SignalRuntimeConfig<T>,
    installed: Vec<InstalledSignalConditionalContract>,
}

pub(super) struct ColdAuthoredTopologies<T: Copy + Ord> {
    roots: BTreeMap<SignalDefinitionTransitionReference, AuthoredTopology<T>>,
    _memory: Option<ExecutionMemoryReservation>,
}

impl<T: Copy + Ord> ColdAuthoredTopologies<T> {
    pub(super) fn new(
        maximum_roots: usize,
        execution: &ExecutionRequest<'_, '_>,
    ) -> Result<Self, D> {
        let bytes = crate::data::retained_storage::btree_structure_charge::<
            SignalDefinitionTransitionReference,
            AuthoredTopology<T>,
        >(maximum_roots)
        .map_err(|_| D::MetadataCapacity)?
        .bytes();
        Ok(Self {
            roots: BTreeMap::new(),
            _memory: execution
                .reserve_retained_memory(bytes)
                .map_err(D::Request)?,
        })
    }

    pub(super) fn fork(
        &mut self,
        execution: &ExecutionRequest<'_, '_>,
        bindings: &SignalGraphInstallationBindings,
        definition: &SignalColdDefinition<'_>,
        vocabulary: &SignalDurableTierVocabulary<T>,
    ) -> Result<
        (
            Box<SignalGraph>,
            SignalRuntimeConfig<T>,
            Vec<InstalledSignalConditionalContract>,
        ),
        D,
    > {
        let root = match self.roots.entry(definition.topology_reference()) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => {
                let topology = definition.read_topology(execution)?;
                let (graph, installed) = bindings
                    .readmit(execution, topology.graph())
                    .map_err(D::Image)?
                    .into_parts();
                let config = SignalRuntimeConfig::readmit_authored_image(
                    execution,
                    topology.runtime(),
                    &graph,
                    vocabulary,
                )
                .map_err(D::Image)?;
                entry.insert(AuthoredTopology {
                    graph,
                    config,
                    installed,
                })
            }
        };
        let (graph, _) = root.graph.fork_owner_branch();
        Ok((
            Box::new(graph),
            root.config.fork_persistent(),
            root.installed.clone(),
        ))
    }
}
