//! What changed between two commits of one product.
use std::collections::BTreeSet;

use super::change::{WorthQueryRecordChange, WorthQuerySemanticChange};
use super::describe;
use super::policies::FieldRef;
use super::records::{CommitRecords, EntityState, RelationState};
use super::regions::{touched_by_commit, MergeRegions, TouchedRecords};
use super::WorthQueryBranchMergeDenial as Denial;
use worth_execution::ExecutionRequest;
use worth_relational::facade::identity::EntityId;
use worth_relational::facade::runtime::RelationalRuntime;
use worth_runtime_world::facade::ProductBranchObservation;

use crate::domain_computation::primary_graph::schema_layout::WorthQueryPrimaryGraphLayout;

/// The net changes between two commits, in record order.
#[derive(Debug)]
pub struct WorthQuerySemanticDiff {
    changes: Vec<WorthQuerySemanticChange>,
    touched: usize,
    walked: usize,
}

/// Where a page ended.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WorthQueryDiffCursor(usize);

#[derive(Clone, Copy, Debug)]
pub struct WorthQueryDiffPage<'diff> {
    changes: &'diff [WorthQuerySemanticChange],
    next: Option<WorthQueryDiffCursor>,
}

impl<'diff> WorthQueryDiffPage<'diff> {
    pub const fn changes(&self) -> &'diff [WorthQuerySemanticChange] {
        self.changes
    }

    /// Where the next page starts, while there is more.
    pub const fn next(&self) -> Option<WorthQueryDiffCursor> {
        self.next
    }
}

impl WorthQuerySemanticDiff {
    pub fn changes(&self) -> &[WorthQuerySemanticChange] {
        &self.changes
    }

    pub fn page(
        &self,
        after: Option<WorthQueryDiffCursor>,
        limit: usize,
    ) -> WorthQueryDiffPage<'_> {
        let start = after.map_or(0, |after| after.0).min(self.changes.len());
        let end = start.saturating_add(limit).min(self.changes.len());
        WorthQueryDiffPage {
            changes: &self.changes[start..end],
            next: (end < self.changes.len()).then_some(WorthQueryDiffCursor(end)),
        }
    }

    /// Records the diff read. Untouched records are not among them.
    pub const fn records_read(&self) -> usize {
        self.touched
    }

    /// Commits the ancestry walk read.
    pub const fn commits_walked(&self) -> usize {
        self.walked
    }
}

/// Everything a diff reads.
pub(super) struct DiffBasis<'a> {
    pub(super) runtime: &'a RelationalRuntime,
    pub(super) execution: &'a ExecutionRequest<'a, 'a>,
    pub(super) layout: &'a WorthQueryPrimaryGraphLayout,
}

impl DiffBasis<'_> {
    /// Complexity: O(records either side touched since their merge bases).
    pub(super) fn between(
        &self,
        regions: &MergeRegions,
        from: &ProductBranchObservation,
        to: &ProductBranchObservation,
    ) -> Result<WorthQuerySemanticDiff, Denial> {
        let mut touched = TouchedRecords::default();
        for base in 0..regions.bases().len() {
            for range in [regions.target(base), regions.source(base)] {
                for commit in touched_by_commit(self.execution, self.runtime, self.layout, range)? {
                    touched.extend(&commit);
                }
            }
        }
        let open = |observed: &ProductBranchObservation| {
            CommitRecords::open(
                self.runtime,
                self.execution,
                observed.basis().relational_basis(),
            )
        };
        let (from, to) = (open(from)?, open(to)?);
        let mut changes = Vec::new();
        for id in &touched.entities {
            self.entity(&mut changes, from.entity(*id)?, to.entity(*id)?);
        }
        for id in &touched.relations {
            let sides = (from.relation(*id)?, to.relation(*id)?);
            self.relation(&mut changes, &from, &to, sides)?;
        }
        Ok(WorthQuerySemanticDiff {
            changes,
            touched: touched.len(),
            walked: regions.walked(),
        })
    }

    fn entity(
        &self,
        changes: &mut Vec<WorthQuerySemanticChange>,
        before: Option<EntityState>,
        after: Option<EntityState>,
    ) {
        let lifecycle = |state: &EntityState, change| WorthQuerySemanticChange::Entity {
            entity: describe::entity(self.layout, state),
            change,
        };
        match (before, after) {
            (None, None) => {}
            (None, Some(after)) => changes.push(lifecycle(&after, WorthQueryRecordChange::Added)),
            (Some(before), None) => {
                changes.push(lifecycle(&before, WorthQueryRecordChange::Removed));
            }
            (Some(before), Some(after)) => {
                let entity = describe::entity(self.layout, &after);
                let fields: BTreeSet<&FieldRef> =
                    before.fields.keys().chain(after.fields.keys()).collect();
                changes.extend(
                    fields
                        .into_iter()
                        .filter(|field| before.fields.get(field) != after.fields.get(field))
                        .map(|field| WorthQuerySemanticChange::Field {
                            entity: entity.clone(),
                            column: describe::column(field),
                            before: before.fields.get(field).cloned(),
                            after: after.fields.get(field).cloned(),
                        }),
                );
            }
        }
    }

    fn relation(
        &self,
        changes: &mut Vec<WorthQuerySemanticChange>,
        from: &CommitRecords<'_>,
        to: &CommitRecords<'_>,
        sides: (Option<RelationState>, Option<RelationState>),
    ) -> Result<(), Denial> {
        let change = match &sides {
            (None, Some(_)) => WorthQueryRecordChange::Added,
            (Some(_), None) => WorthQueryRecordChange::Removed,
            (Some(before), Some(after)) if before != after => WorthQueryRecordChange::Moved,
            _ => return Ok(()),
        };
        let Some(state) = sides.1.or(sides.0) else {
            return Ok(());
        };
        let end = |id: EntityId| match to.entity(id)? {
            None => from.entity(id),
            held => Ok(held),
        };
        let ends = (end(state.from)?, end(state.to)?);
        let named = describe::relation(self.layout, &state, ends);
        changes.push(WorthQuerySemanticChange::Relation {
            relation: named.relation,
            from: named.from,
            to: named.to,
            change,
        });
        Ok(())
    }
}
