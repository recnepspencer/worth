//! The derived outputs a published merge leaves to derive again.
//!
//! The target's retained outputs say what each of them read. A merge commit marks
//! those reads as any commit does, so an output whose reads it left alone is not
//! among the answers.
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use worth_execution::ExecutionRequest;
use worth_foundational::facade::AspectValue;
use worth_merge_algebra::causal_recompute::selected_in_order;
use worth_query_declaration::facade::application_schema::fragment::{
    ColumnIdentity, RecordSelection,
};
use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;
use worth_query_execution_lineage::facade::ports::PrimaryGraphIntegrationHandleInternalPort as _;
use worth_query_execution_query::facade::ports::ApplicationRuntimeCoreInternalPort as _;
use worth_query_installation::facade::ApplicationSchema;
use worth_relational::facade::identity::{EntityId, PartitionId};
use worth_relational::facade::runtime::RelationalRuntime;
use worth_runtime_world::facade::ProductBranchObservation;

use super::derived_touches::WorthQueryDerivedOutput;
use super::disclosure::Projection;
use super::emergency_elevation::ElevationKinds;
use super::records::CommitRecords;
use super::subject_reach::reach_column;
use super::WorthQueryBranchMergeDenial as Denial;
use crate::domain_computation::primary_graph::output_lineage::RecordedSettlementIdentity;
use crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime;

/// A family a program derives again after a merge, and the unique column that
/// names the record each of its outputs is of.
#[derive(Clone, Copy)]
pub struct WorthQueryRecomputedFamily {
    family: &'static str,
    key: ColumnIdentity,
}

impl WorthQueryRecomputedFamily {
    pub fn of<Key: RecordSelection>(family: &'static str, key: Key) -> Self {
        Self {
            family,
            key: key.identity(),
        }
    }

    pub(super) const fn name(&self) -> &'static str {
        self.family
    }

    pub(super) const fn key(&self) -> &ColumnIdentity {
        &self.key
    }
}

/// One output to derive again.
#[derive(Clone, Debug, PartialEq)]
pub struct WorthQueryAffectedOutput {
    family: usize,
    key: AspectValue,
}

impl WorthQueryAffectedOutput {
    /// The position of its family, among those asked about.
    pub const fn family(&self) -> usize {
        self.family
    }

    /// The key of the record it is of, as the target holds it.
    pub const fn key(&self) -> &AspectValue {
        &self.key
    }
}

/// A retained output of the target, and what it consumed.
pub(super) struct Retained {
    pub(super) family: usize,
    pub(super) source: EntityId,
    settlement: Arc<RecordedSettlementIdentity>,
    consumed: Vec<Arc<RecordedSettlementIdentity>>,
    pub(super) moved: bool,
    pub(super) facts: crate::domain_computation::primary_graph::output_lineage::RetainedSourceFacts,
}

/// The outputs of `families` the target has to derive again: each it retains whose
/// reads moved, each that consumed such an output, and each of `derived` whose
/// record the merged records hold, found by its key. A retained output comes after
/// those it consumed; one only a side derived comes in its family's declared order.
///
/// In addition to lineage and record access, O((retained + owed) log(retained
/// + owed) + dependency edges * log(retained)).
pub fn affected_outputs<Schema: ApplicationSchema>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    execution: &ExecutionRequest<'_, '_>,
    target: &ProductBranchObservation,
    families: &[WorthQueryRecomputedFamily],
    derived: &[WorthQueryDerivedOutput],
) -> Result<Vec<WorthQueryAffectedOutput>, Denial> {
    if families.is_empty() {
        return Ok(Vec::new());
    }
    let graph = application.inner.runtime.primary_provider_ref().graph_ref();
    let layout = graph.layout_ref();
    let keys = families
        .iter()
        .map(|family| reach_column(&layout, &family.key))
        .collect::<Result<Vec<_>, _>>()?;
    let elevation = ElevationKinds::installed(application);
    graph.with_runtime(execution, |runtime| {
        let retained = retained(application, execution, runtime, target, families)?;
        let records = CommitRecords::open(
            runtime,
            execution,
            &Projection::Whole,
            &elevation,
            target.basis().relational_basis(),
        )?;
        // Retained outputs in consumed-first order, then those only a side derived.
        let mut answers: Vec<WorthQueryAffectedOutput> = Vec::new();
        let mut seen = BTreeSet::new();
        let mut push = |family: usize, key: AspectValue| {
            if seen.insert((family, key.clone())) {
                answers.push(WorthQueryAffectedOutput { family, key });
            }
        };
        let moved: Vec<_> = retained.iter().map(|output| output.moved).collect();
        for at in affected(&retained, &moved) {
            let (family, source) = (retained[at].family, retained[at].source);
            let (kind, key) = &keys[family];
            // The record of an output may be gone from the target.
            let held = records.entity(source)?.filter(|held| held.kind == *kind);
            if let Some(key) = held.and_then(|held| held.fields.get(key).cloned()) {
                push(family, key);
            }
        }
        // Those only a side derived have no lineage on the target to order them
        // by, so they follow their families' declared order: a family is
        // declared after those its producers consume.
        let mut positions = BTreeMap::new();
        for (position, family) in families.iter().enumerate() {
            positions.entry(family.family).or_insert(position);
        }
        let mut owed = BTreeMap::<_, Vec<_>>::new();
        for output in derived {
            if let (Some(&family), Some(key)) = (positions.get(output.family()), output.key()) {
                owed.entry(family).or_default().push(key);
            }
        }
        for (family, keys) in owed {
            for key in keys {
                push(family, key.clone());
            }
        }
        Ok(answers)
    })
}

/// Every output of `families` the target retains.
pub(super) fn retained<Schema: ApplicationSchema>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    execution: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    target: &ProductBranchObservation,
    families: &[WorthQueryRecomputedFamily],
) -> Result<Vec<Retained>, Denial> {
    let graph = application.inner.runtime.primary_provider_ref().graph_ref();
    let authority = application.inner.runtime.authority_identity().as_u64();
    let schema = application.inner.installed_schema.binding_identity();
    let snapshot =
        crate::domain_computation::primary_graph::exact_basis_access::open_exact_basis_snapshot(
            runtime,
            target.basis().relational_basis(),
        )
        .map_err(|_| Denial::HistoryUnavailable)?;
    let selected = runtime.read_truth().positioned_snapshot(&snapshot).ok();
    let owner = &graph.source_owner_ref().invalidation_owner;
    let mut retained = Vec::new();
    let read = (|| {
        let marks = match &selected {
            Some(selected) => owner.align_currentness(selected)?.ok(),
            None => None,
        };
        let lineage = graph
            .output_lineage_ref()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for (family, named) in families.iter().enumerate() {
            for scope in lineage.family_scopes(execution, named.family)? {
                let current = lineage.resolve_current_family(
                    execution,
                    authority,
                    &schema,
                    scope,
                    named.family,
                    target.lifecycle_incarnation(),
                    target.reference_generation().get(),
                )?;
                for candidate in current.candidates {
                    let moved = marks.as_ref().is_none_or(|marks| {
                        marks.may_need_recomputation(&candidate.settlement_identity)
                    });
                    retained.push(Retained {
                        family,
                        source: EntityId::new(
                            PartitionId(scope.partition_id()),
                            scope.local_slot(),
                            scope.generation(),
                        ),
                        settlement: candidate.settlement_identity,
                        consumed: (candidate.consumed_outputs.iter())
                            .map(|consumed| Arc::clone(consumed.identity()))
                            .collect(),
                        moved,
                        facts: candidate.observed_source_facts,
                    });
                }
            }
        }
        Ok::<_, worth_relational::facade::mvcc::CompanionPreflightStop>(())
    })();
    crate::relational_snapshot_release::release_query_snapshot(runtime, &snapshot);
    read.map_err(|_| Denial::HistoryUnavailable)?;
    Ok(retained)
}

/// The positions of the outputs to derive again, each after those it consumed.
pub(super) fn affected(retained: &[Retained], moved: &[bool]) -> Vec<usize> {
    let positions: BTreeMap<_, _> = retained
        .iter()
        .enumerate()
        .map(|(at, output)| (&output.settlement, at))
        .collect();
    let parents: Vec<Vec<_>> = retained
        .iter()
        .map(|output| {
            output
                .consumed
                .iter()
                .filter_map(|parent| positions.get(parent).copied())
                .collect()
        })
        .collect();
    selected_in_order(moved, &parents)
}
