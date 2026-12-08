//! What changed between two commits of one product.
use std::collections::BTreeSet;

use super::change::{WorthQueryRecordChange, WorthQuerySemanticChange};
use super::derived_touches::{DerivedTouches, FreshFamilies};
use super::describe;
use super::disclosure::Projection;
use super::emergency_elevation::ElevationKinds;
use super::explained::values;
use super::naming::diff_naming;
use super::policies::FieldRef;
use super::records::{CommitRecords, EntityState, RelationState};
use super::regions::{CommitTouches, MergeRegions, TouchReader, TouchedRecords};
use super::workflows::{workflow_name, workflow_touches};
use super::WorthQueryBranchMergeDenial as Denial;
use worth_execution::ExecutionRequest;
use worth_relational::facade::identity::EntityId;
use worth_relational::facade::runtime::RelationalRuntime;
use worth_runtime_world::facade::ProductBranchObservation;

use crate::domain_computation::primary_graph::schema_layout::WorthQueryPrimaryGraphLayout;
use crate::domain_computation::primary_graph::workflow::merge::{
    complete_scopes, group_touches, scope_changes, WorkflowInstances, WorkflowView,
};

/// The net changes between two commits, in record order.
#[derive(Debug, serde::Serialize)]
pub struct WorthQuerySemanticDiff {
    changes: Vec<WorthQuerySemanticChange>,
    /// What the diff read, which is of the whole product.
    read: Option<DiffWork>,
}

#[derive(Clone, Copy, Debug, serde::Serialize)]
struct DiffWork {
    records: usize,
    commits: usize,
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
    pub fn into_changes(self) -> Vec<WorthQuerySemanticChange> {
        self.changes
    }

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

    /// Records the diff read. Untouched records are not among them. Absent where
    /// only part of the product is shown.
    pub fn records_read(&self) -> Option<usize> {
        self.read.map(|read| read.records)
    }

    /// Commits the ancestry walk read. Absent where only part of the product is
    /// shown.
    pub fn commits_walked(&self) -> Option<usize> {
        self.read.map(|read| read.commits)
    }
}

/// Everything a diff reads.
pub(super) struct DiffBasis<'a> {
    pub(super) runtime: &'a RelationalRuntime,
    pub(super) execution: &'a ExecutionRequest<'a, 'a>,
    pub(super) layout: &'a WorthQueryPrimaryGraphLayout,
    pub(super) shown: &'a Projection,
    pub(super) elevation: &'a ElevationKinds,
    pub(super) fresh: &'a FreshFamilies,
}

impl DiffBasis<'_> {
    /// Complexity: O(records either side touched since their merge bases).
    pub(super) fn between(
        &self,
        regions: &MergeRegions,
        from: &ProductBranchObservation,
        to: &ProductBranchObservation,
    ) -> Result<WorthQuerySemanticDiff, Denial> {
        let reader = TouchReader {
            runtime: self.runtime,
            execution: self.execution,
            layout: self.layout,
            shown: self.shown,
            elevation: self.elevation,
            guard_transfer: false,
            derived: DerivedTouches::SetAside(self.fresh),
        };
        let (mut touches, mut touched) = (CommitTouches::default(), TouchedRecords::default());
        for range in regions
            .target_ranges()
            .iter()
            .chain(regions.source_ranges())
        {
            touched.extend(&touches.read(reader, range)?);
        }
        let open = |observed: &ProductBranchObservation| {
            CommitRecords::open(
                self.runtime,
                self.execution,
                self.shown,
                self.elevation,
                observed.basis().relational_basis(),
            )
        };
        let ends = (from, to);
        let (from, to) = (open(from)?, open(to)?);
        let mut changes = Vec::new();
        for id in &touched.entities {
            self.entity(&mut changes, from.entity(*id)?, to.entity(*id)?);
        }
        for id in &touched.relations {
            let sides = (from.relation(*id)?, to.relation(*id)?);
            self.relation(&mut changes, (&from, &to), sides)?;
        }
        self.workflows(&mut changes, &touched, (&from, &to), ends)?;
        if self.shown.is_whole() && self.layout.declares_persistent_names() {
            diff_naming(self, regions, &touched, ends, &mut changes)?;
        }
        if !self.shown.is_whole() {
            super::canonical_order::sort(&mut changes, &mut []);
        }
        Ok(WorthQuerySemanticDiff {
            changes,
            read: self.shown.is_whole().then(|| DiffWork {
                records: touched.len(),
                commits: regions.walked(),
            }),
        })
    }

    /// Every workflow the commits touched that is not the same in both.
    fn workflows(
        &self,
        changes: &mut Vec<WorthQuerySemanticChange>,
        touched: &TouchedRecords,
        (from, to): (&CommitRecords<'_>, &CommitRecords<'_>),
        ends: (&ProductBranchObservation, &ProductBranchObservation),
    ) -> Result<(), Denial> {
        if !touched.touches_workflows() {
            return Ok(());
        }
        let layout = self.layout.workflow();
        let open = |end: &ProductBranchObservation| {
            let basis = end.basis().relational_basis();
            WorkflowView::open(self.runtime, self.execution, basis)
        };
        let views = (open(ends.0)?, open(ends.1)?);
        let scopes = group_touches(layout, &workflow_touches(touched, &[to, from])?);
        for scope in complete_scopes(layout, &[&views.1, &views.0], scopes)? {
            for (of, change) in scope_changes(layout, &scope, (&views.0, &views.1))? {
                let named = WorkflowInstances {
                    layout,
                    view: &views.1,
                };
                let names = match named.names(of)? {
                    None => {
                        let named = WorkflowInstances {
                            layout,
                            view: &views.0,
                        };
                        named.names(of)?
                    }
                    names => names,
                };
                let subject = match names.as_ref().and_then(|names| names.subject) {
                    None => None,
                    Some(id) => match to.entity(id)? {
                        None => from.entity(id)?,
                        held => held,
                    },
                };
                let subject = subject.map(|held| describe::entity(self.layout, self.shown, &held));
                changes.push(WorthQuerySemanticChange::Workflow {
                    workflow: workflow_name(names),
                    subject,
                    change,
                });
            }
        }
        Ok(())
    }

    pub(super) fn entity(
        &self,
        changes: &mut Vec<WorthQuerySemanticChange>,
        before: Option<EntityState>,
        after: Option<EntityState>,
    ) {
        let lifecycle = |state: &EntityState, change| WorthQuerySemanticChange::Entity {
            entity: describe::entity(self.layout, self.shown, state),
            change,
            values: values(self.layout, state),
        };
        match (before, after) {
            (None, None) => {}
            (None, Some(after)) => changes.push(lifecycle(&after, WorthQueryRecordChange::Added)),
            (Some(before), None) => {
                changes.push(lifecycle(&before, WorthQueryRecordChange::Removed));
            }
            (Some(before), Some(after)) => {
                let entity = describe::entity(self.layout, self.shown, &after);
                let fields: BTreeSet<&FieldRef> =
                    before.fields.keys().chain(after.fields.keys()).collect();
                changes.extend(
                    fields
                        .into_iter()
                        .filter(|field| before.fields.get(field) != after.fields.get(field))
                        .map(|field| {
                            describe::field_change(
                                self.layout,
                                after.kind,
                                entity.clone(),
                                field,
                                (before.fields.get(field), after.fields.get(field)),
                                None,
                            )
                        }),
                );
            }
        }
    }

    fn relation(
        &self,
        changes: &mut Vec<WorthQuerySemanticChange>,
        (from, to): (&CommitRecords<'_>, &CommitRecords<'_>),
        sides: (Option<RelationState>, Option<RelationState>),
    ) -> Result<(), Denial> {
        let end = |id: EntityId| match to.entity(id)? {
            None => from.entity(id),
            held => Ok(held),
        };
        self.relation_from(changes, end, sides)
    }

    pub(super) fn relation_from(
        &self,
        changes: &mut Vec<WorthQuerySemanticChange>,
        end: impl Fn(EntityId) -> Result<Option<EntityState>, Denial>,
        sides: (Option<RelationState>, Option<RelationState>),
    ) -> Result<(), Denial> {
        let Some(state) = sides.1.as_ref().or(sides.0.as_ref()) else {
            return Ok(());
        };
        let ends = (end(state.from)?, end(state.to)?);
        let named = describe::relation(self.layout, self.shown, state, ends);
        let change = match &sides {
            (None, Some(_)) => Some(WorthQueryRecordChange::Added),
            (Some(_), None) => Some(WorthQueryRecordChange::Removed),
            (Some(before), Some(after)) => (super::relations::edge(before)
                != super::relations::edge(after))
            .then_some(WorthQueryRecordChange::Moved),
            (None, None) => None,
        };
        if self.shown.is_whole() {
            super::relation_payload::describe_changes(
                self.layout,
                changes,
                &named,
                sides.0.as_ref().map(|state| &state.fields),
                sides.1.as_ref().map(|state| &state.fields),
            );
        }
        if let Some(change) = change {
            changes.push(WorthQuerySemanticChange::Relation {
                relation: named.relation,
                from: named.from,
                to: named.to,
                change,
                decision: None,
            });
        }
        Ok(())
    }
}
