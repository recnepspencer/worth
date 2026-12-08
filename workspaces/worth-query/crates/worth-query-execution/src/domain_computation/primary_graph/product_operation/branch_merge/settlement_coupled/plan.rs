//! Select declared outputs against the actual applied settlement prefix.
use std::collections::{BTreeMap, BTreeSet};
use worth_execution::ExecutionRequest;
use worth_foundational::facade::{
    AspectFieldLocator, AspectValue, CanonicalFieldPath, LocatorAuthority,
};
use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;
use worth_query_execution_lineage::facade::ports::PrimaryGraphIntegrationHandleInternalPort as _;

use worth_query_installation::facade::ApplicationSchema;
use worth_relational::facade::{
    identity::{EntityId, KindId},
    mvcc::{RelationalAuthoredCoupledCandidate, TransactionCommitError},
    runtime::{RelationalAppliedCandidateReadIdentity, RelationalPinnedRead, RelationalRuntime},
    transactions::CommitExecutionDenialKind,
};
use worth_runtime_world::facade::ProductBranchObservation;

use super::super::intents::Birth;
use super::super::recompute::{affected, retained, Retained};
use super::super::subject_reach::reach_column;
use super::super::{outcome::WorthQueryMergePreview, WorthQueryBranchMergeDenial as Denial};
use super::families::{WorthQuerySettledOutput, WorthQuerySettlementCoupledFamily};
use crate::domain_computation::primary_graph::{
    WorthQueryApplicationObservedFact as Fact, WorthQueryPrimaryGraphApplicationRuntime,
};

type Candidate = RelationalPinnedRead<RelationalAppliedCandidateReadIdentity>;

pub(super) struct PlannedCoupledOutput {
    pub(super) family_idx: usize,
    pub(super) family: &'static str,
    pub(super) source: EntityId,
    pub(super) key: AspectValue,
}

/// The retained lineage and side outputs available before the merge runs.
pub(super) struct RecomputePlan {
    retained: Vec<Retained>,
    drafted: BTreeMap<(usize, EntityId), Option<AspectValue>>,
    keys: Vec<(KindId, AspectFieldLocator)>,
}

impl RecomputePlan {
    pub(super) fn begin<Schema: ApplicationSchema>(
        application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        execution: &ExecutionRequest<'_, '_>,
        target: &ProductBranchObservation,
        preview: &WorthQueryMergePreview,
        families: &[WorthQuerySettlementCoupledFamily],
    ) -> Result<Self, Denial> {
        let graph = (&application.inner.primary_provider).graph_ref();
        let layout = graph.layout_ref();
        let declared: Vec<_> = families.iter().map(|entry| *entry.family()).collect();
        let keys = declared
            .iter()
            .map(|entry| {
                let (kind, field) = reach_column(&layout, entry.key())?;
                Ok((
                    kind,
                    AspectFieldLocator::new(
                        LocatorAuthority::Authoritative,
                        field.aspect,
                        CanonicalFieldPath::single(field.field),
                    ),
                ))
            })
            .collect::<Result<Vec<_>, Denial>>()?;
        let retained = graph.with_runtime(execution, |runtime| {
            retained(application, execution, runtime, target, &declared)
        })?;
        let drafted = preview
            .derived_outputs()
            .iter()
            .filter_map(|output| {
                let family = declared
                    .iter()
                    .position(|entry| entry.name() == output.family())?;
                Some(((family, output.source()), output.key().cloned()))
            })
            .collect();
        Ok(Self {
            retained,
            drafted,
            keys,
        })
    }

    /// Routes of installed outputs available to the staged dependency graph.
    pub(super) fn roster(
        &self,
        families: &[WorthQuerySettlementCoupledFamily],
    ) -> Vec<(&'static str, EntityId)> {
        self.retained
            .iter()
            .map(|out| (out.family, out.source))
            .chain(self.drafted.keys().copied())
            .map(|(family, source)| (families[family].family().name(), source))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    }

    pub(super) fn select(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        runtime: &RelationalRuntime,
        target: &ProductBranchObservation,
        (candidate, staged): (&RelationalAuthoredCoupledCandidate<'_>, &Candidate),
        families: &[WorthQuerySettlementCoupledFamily],
    ) -> Result<Vec<PlannedCoupledOutput>, Denial> {
        let snapshot = crate::domain_computation::primary_graph::exact_basis_access::open_exact_basis_snapshot(
            runtime, target.basis().relational_basis(),
        ).map_err(|_| Denial::HistoryUnavailable)?;
        let marks = self.mark(execution, runtime, &snapshot, staged);
        crate::relational_snapshot_release::release_query_snapshot(runtime, &snapshot);
        let marks = marks?;

        let selected = affected(&self.retained, &marks)
            .into_iter()
            .map(|at| {
                let retained = &self.retained[at];
                (retained.family, retained.source)
            })
            .chain(self.drafted.keys().copied());

        let mut scoped = BTreeSet::new();
        let mut planned = Vec::new();
        for (family_idx, source) in selected {
            if !scoped.insert((family_idx, source)) {
                continue;
            }
            let Some((source, key)) =
                self.staged_source(execution, candidate, staged, family_idx, source)?
            else {
                continue;
            };
            planned.push(PlannedCoupledOutput {
                family_idx,
                family: families[family_idx].family().name(),
                source,
                key,
            });
        }
        Ok(planned)
    }

    fn staged_source(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        candidate: &RelationalAuthoredCoupledCandidate<'_>,
        staged: &Candidate,
        family: usize,
        source: EntityId,
    ) -> Result<Option<(EntityId, AspectValue)>, Denial> {
        if let Some(key) = self.key(execution, staged, family, source)? {
            return Ok(Some((source, key)));
        }
        let Some(key) = self.drafted.get(&(family, source)).and_then(Option::as_ref) else {
            return Ok(None);
        };
        let reference = Birth::Fresh.entity_reference(source, self.keys[family].0);
        let restored = candidate
            .settlement_created_entity(execution, &reference)
            .map_err(|error| match error {
                TransactionCommitError::Execution { denial, .. } => {
                    let CommitExecutionDenialKind::Cause(cause) = denial.kind;
                    Denial::Read(cause)
                }
                _ => Denial::NotAdmissible,
            })?;
        let Some(restored) = restored else {
            return Ok(None);
        };
        if self.key(execution, staged, family, restored)?.as_ref() != Some(key) {
            return Err(Denial::NotAdmissible);
        }
        Ok(Some((restored, key.clone())))
    }

    fn mark(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        runtime: &RelationalRuntime,
        snapshot: &worth_relational::facade::snapshots::SnapshotHandle,
        staged: &Candidate,
    ) -> Result<Vec<bool>, Denial> {
        self.retained.iter().map(|output| {
            if output.moved || self.drafted.contains_key(&(output.family, output.source)) {
                return Ok(true);
            }
            for fact in output.facts.postconditions().iter() {
                // Consumed publications are edges of the lineage graph.
                if matches!(fact, Fact::SourcePublication { .. })
                    || matches!(fact, Fact::ManagedIndexSource { observation } if observation.key().previous_output)
                {
                    continue;
                }
                match fact.remains_equal_in_image(runtime, execution, snapshot, Some(staged)) {
                    Ok(true) => {}
                    Ok(false) => return Ok(true),
                    Err(cause) if cause.kind() == worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenialKind::MissingAuthoritativeFact
                        && cause.relational_execution_cause().is_none()
                        && cause.native_query_read_stop().is_none()
                        && cause.allocation_denial().is_none() => return Ok(true),
                    Err(cause) => {
                        return Err(cause.relational_execution_cause().map_or(Denial::HistoryUnavailable, Denial::Read));
                    }
                }
            }
            Ok(false)
        }).collect()
    }

    pub(super) fn settled_outputs(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        staged: &Candidate,
        families: &[WorthQuerySettlementCoupledFamily],
        routes: &[(&str, EntityId)],
    ) -> Result<Vec<WorthQuerySettledOutput>, Denial> {
        let mut outputs = Vec::new();
        let mut seen = BTreeSet::new();
        for &(family, source) in routes {
            let Some(index) = families
                .iter()
                .position(|entry| entry.family().name() == family)
            else {
                continue;
            };
            if seen.insert((index, source))
                && let Some(key) = self.key(execution, staged, index, source)?
            {
                outputs.push(WorthQuerySettledOutput {
                    family: families[index].family().name(),
                    source,
                    key,
                });
            }
        }
        Ok(outputs)
    }

    fn key(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        staged: &Candidate,
        family: usize,
        source: EntityId,
    ) -> Result<Option<AspectValue>, Denial> {
        use worth_query_execution_lineage::facade::domain_computation::primary_graph::application_attempt::observation::{
            observe_field_from_view_admitted, WorthQueryApplicationFieldObservation,
        };
        let (kind, locator) = &self.keys[family];
        Ok(observe_field_from_view_admitted(
            &staged.project_candidate(),
            execution,
            source,
            *kind,
            locator,
            |field| WorthQueryApplicationFieldObservation::from(field).into_value(),
        )?
        .flatten())
    }
}
