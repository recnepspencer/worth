//! Actual candidate state adapters borrow the one original aggregate payer.
use super::funding::{AggregateWork, BuildResult, PlanDenial};
use super::observations::Acquisition;
use crate::contracts::identity::data::primitives::KindId;
use crate::contracts::identity::data::record_ids::EntityId;
use crate::contracts::validation::data::structural_read::StructuralRelationRecord;
use crate::derived_relation::evaluation::SourceRead;
use crate::derived_relation::{
    DerivedRelationAdjacency as Adjacency, DerivedRelationDenial as DefinitionDenial,
    DerivedRelationReadDenial as Denial, DerivedRelationReads as Reads,
};
use crate::validation::engine::state_view::InvariantStateView;
use std::cell::RefCell;
use worth_execution::MapKernelFailure;
pub mod retirement;

pub(super) fn with_views<T>(
    before: &InvariantStateView<'_>,
    after: &InvariantStateView<'_>,
    has_entity_deletions: bool,
    mark_unavailable: Option<&dyn Fn(EntityId)>,
    work: &mut AggregateWork<'_, '_, '_, '_>,
    read: impl FnOnce(
        &mut StateSource<'_, '_, '_, '_, '_, '_, '_>,
        &mut StateSource<'_, '_, '_, '_, '_, '_, '_>,
    ) -> Result<T, Denial>,
) -> BuildResult<T> {
    let work = RefCell::new(work);
    let failure = RefCell::new(None);
    let mut before = StateSource {
        view: before,
        retirement_basis: None,
        mark_unavailable: None,
        work: &work,
        failure: &failure,
        reads: Reads::default(),
        capture_successors: false,
    };
    let mut after = StateSource {
        view: after,
        retirement_basis: has_entity_deletions.then_some(before.view),
        mark_unavailable,
        work: &work,
        failure: &failure,
        reads: Reads::default(),
        capture_successors: false,
    };
    let result = read(&mut before, &mut after);
    // The private callback cannot swallow a real original funding refusal.
    // No RefMut survives any SourceRead method or another adapter invocation.
    match failure.into_inner() {
        Some(cause) => Err(cause),
        None => result.map_err(|cause| MapKernelFailure::Domain(PlanDenial::DerivedRead(cause))),
    }
}

pub(super) struct StateSource<'view, 'state, 'borrow, 'work, 'scope, 'authority, 'memory> {
    view: &'view InvariantStateView<'state>,
    retirement_basis: Option<&'view InvariantStateView<'state>>,
    mark_unavailable: Option<&'view dyn Fn(EntityId)>,
    work: &'view RefCell<&'borrow mut AggregateWork<'work, 'scope, 'authority, 'memory>>,
    failure: &'view RefCell<Option<MapKernelFailure<PlanDenial>>>,
    reads: Reads,
    pub(super) capture_successors: bool,
}
impl StateSource<'_, '_, '_, '_, '_, '_, '_> {
    fn funded<T>(&self, result: BuildResult<T>) -> Result<T, Denial> {
        result.map_err(|cause| {
            let mut captured = self.failure.borrow_mut();
            if captured.is_none() {
                *captured = Some(cause);
            }
            // This sentinel never crosses with_views: it returns the captured
            // exact cause, preserving direct original stops and categories.
            DefinitionDenial::WorkBudgetExceeded.into()
        })
    }
    fn acquired(&self, kind: Acquisition) -> Result<(), Denial> {
        let result = self.work.borrow_mut().acquired_source(kind);
        self.funded(result)
    }

    /// Non-deleting reads add one O(1) check per existing adjacency acquisition.
    /// Retirement filtering visits only the acquired adjacency, without a roster
    /// or another allocation. The mutation owner supplies both actual images.
    fn exclude_retired_edges(
        &mut self,
        records: &mut Vec<StructuralRelationRecord>,
    ) -> Result<(), Denial> {
        if self.retirement_basis.is_none() {
            return Ok(());
        }
        let mut kept = 0;
        for read in 0..records.len() {
            let edge = &records[read];
            if self.retired_endpoint(edge.source)? || self.retired_endpoint(edge.target)? {
                continue;
            }
            records.swap(kept, read);
            kept += 1;
        }
        records.truncate(kept);
        Ok(())
    }

    /// Only a live before-image and absent candidate image prove retirement.
    /// An endpoint already missing before this candidate remains a read refusal.
    fn retired_endpoint(&mut self, entity: EntityId) -> Result<bool, Denial> {
        let Some(before) = self.retirement_basis else {
            return Ok(false);
        };
        self.checkpoint(1)?;
        match retirement::classify(before, self.view, entity) {
            retirement::EndpointRetirement::Current => {
                self.acquired(Acquisition::Entity)?;
                Ok(false)
            }
            retirement::EndpointRetirement::RetiredByCandidate => {
                self.acquired(Acquisition::Entity)?;
                Ok(true)
            }
            retirement::EndpointRetirement::Unavailable => Ok(false),
        }
    }
}
impl SourceRead for StateSource<'_, '_, '_, '_, '_, '_, '_> {
    fn checkpoint(&mut self, units: usize) -> Result<(), Denial> {
        let result = self.work.borrow_mut().checkpoint(units as u64);
        self.funded(result)
    }
    fn retain(&mut self, bytes: usize) -> Result<(), Denial> {
        let result = self.work.borrow_mut().retain(bytes as u64);
        self.funded(result)
    }
    fn check_scratch_peak(&mut self, bytes: usize) -> Result<(), Denial> {
        let result = self.work.borrow_mut().check_scratch_peak(bytes as u64);
        self.funded(result)
    }
    fn entity_kind(&mut self, id: EntityId) -> Result<KindId, Denial> {
        self.checkpoint(1)?;
        let Some(entity) = self.view.entity_metadata(id) else {
            if let Some(mark) = self.mark_unavailable {
                mark(id);
                let result = self
                    .work
                    .borrow_mut()
                    .invalid(PlanDenial::MemberUnavailable);
                return self.funded(result);
            }
            return Err(DefinitionDenial::RecordUnavailable.into());
        };
        self.acquired(Acquisition::Entity)?;
        self.funded(self.work.borrow_mut().witness_entity(&entity))?;
        self.reads.entity_records = self
            .reads
            .entity_records
            .checked_add(1)
            .ok_or(DefinitionDenial::WorkBudgetExceeded)?;
        Ok(entity.kind_id)
    }
    fn adjacency(&mut self, probe: Adjacency) -> Result<Vec<StructuralRelationRecord>, Denial> {
        self.funded(self.work.borrow_mut().witness_adjacency(
            self.view,
            probe.anchor,
            probe.outgoing,
            probe.relation,
        ))?;
        let count = self
            .view
            .relation_candidate_count(probe.anchor, probe.outgoing);
        self.retain(
            count
                .checked_mul(size_of::<
                    crate::contracts::identity::data::record_ids::RelationId,
                >())
                .and_then(|n| {
                    n.checked_add(size_of::<
                        Vec<crate::contracts::identity::data::record_ids::RelationId>,
                    >())
                })
                .ok_or(DefinitionDenial::WorkBudgetExceeded)?,
        )?;
        self.checkpoint(
            count
                .checked_mul(8)
                .and_then(|n| n.checked_add(1))
                .ok_or(DefinitionDenial::WorkBudgetExceeded)?,
        )?;
        let ids = if probe.outgoing {
            self.view
                .outgoing_relations_for_entity_observed(probe.anchor, || {
                    self.acquired(Acquisition::Relation)
                })?
        } else {
            self.view
                .incoming_relations_for_entity_observed(probe.anchor, || {
                    self.acquired(Acquisition::Relation)
                })?
        };
        self.acquired(Acquisition::Adjacency)?;
        self.reads.adjacency_lists = self
            .reads
            .adjacency_lists
            .checked_add(1)
            .ok_or(DefinitionDenial::WorkBudgetExceeded)?;
        let mut records = Vec::new();
        for id in ids {
            self.checkpoint(1)?;
            let Some(record) = self.view.relation_metadata(id) else {
                continue;
            };
            self.acquired(Acquisition::Relation)?;
            self.reads.relation_records = self
                .reads
                .relation_records
                .checked_add(1)
                .ok_or(DefinitionDenial::WorkBudgetExceeded)?;
            if record.kind_id == probe.relation {
                self.retain(size_of::<StructuralRelationRecord>())?;
                records.push(StructuralRelationRecord {
                    relation_id: id,
                    kind_id: record.kind_id,
                    source: record.source,
                    target: record.target,
                });
            }
        }
        self.exclude_retired_edges(&mut records)?;
        Ok(records)
    }
    fn record_successor(
        &mut self,
        source: &crate::contracts::graph_member::key::NativeMemberKey,
        endpoints: &[crate::contracts::graph_member::key::NativeMemberKey],
    ) -> Result<(), Denial> {
        if self.capture_successors && self.work.borrow().wants_successors() {
            let result = match endpoints {
                [target] => {
                    self.work
                        .borrow_mut()
                        .successor(super::pinned::RelationEdgeStep::Derived {
                            source: source.clone(),
                            target: target.clone(),
                        })
                }
                _ => self.work.borrow().invalid(PlanDenial::InvalidPermutation),
            };
            self.funded(result)?;
        }
        Ok(())
    }
    fn reads(&self) -> Reads {
        self.reads
    }
}

#[cfg(test)]
pub mod tests;
