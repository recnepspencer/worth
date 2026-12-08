//! The workflow records of one merge. The workflow engine decides them, and this
//! only reads them for it and writes what it decided.
use std::collections::BTreeMap;

use worth_foundational::facade::AspectValue;
use worth_relational::facade::identity::EntityId;
use worth_runtime_world::facade::PatchDirection;

use super::change::WorthQuerySemanticChange;
use super::conflict::{
    WorthQueryConflictKind as Kind, WorthQueryConflictSubject as Subject, WorthQueryMergeConflict,
    WorthQueryMergedEntity,
};
use super::describe;
use super::draft::{DraftBasis, Fate, MergeDraft};
use super::explained::{WorthQueryConflictValues, WorthQueryEvidenceConflict};
use super::intents::{Birth, MergeIntents};
use super::opened_sides::OpenedSides;
use super::policies::FieldRef;
use super::records::{CommitRecords, EntityState};
use super::regions::TouchedRecords;
use super::WorthQueryBranchMergeDenial as Denial;
use crate::domain_computation::primary_graph::workflow::merge::{
    complete_scopes, group_touches, WorkflowDecision, WorkflowEvidenceCause, WorkflowInstanceNames,
    WorkflowMergeParticipant, WorkflowPatchUse, WorkflowRefusal, WorkflowScope,
    WorkflowStaleEvidence, WorkflowTouch, WorkflowView,
};

mod merged_records;
use merged_records::MergedRecords;

/// Every touched workflow record, as the first of `views` that holds it does.
pub(super) fn workflow_touches(
    touched: &TouchedRecords,
    views: &[&CommitRecords<'_>],
) -> Result<Vec<WorkflowTouch>, Denial> {
    let mut touches = Vec::new();
    for entity in &touched.workflow_entities {
        for view in views {
            if let Some(held) = view.entity(*entity)? {
                touches.push(WorkflowTouch::Entity {
                    entity: *entity,
                    kind: held.kind,
                });
                break;
            }
        }
    }
    for relation in &touched.workflow_relations {
        for view in views {
            if let Some(held) = view.relation(*relation)? {
                touches.push(WorkflowTouch::Relation {
                    relation: *relation,
                    kind: held.kind,
                    from: held.from,
                    to: held.to,
                });
                break;
            }
        }
    }
    Ok(touches)
}

/// Draft every touched workflow, once the application's records are decided.
pub(super) fn draft_workflows(
    basis: &DraftBasis<'_>,
    draft: &mut MergeDraft,
    sides: &OpenedSides<'_, '_>,
    fates: &BTreeMap<EntityId, Fate>,
    touched: &TouchedRecords,
) -> Result<(), Denial> {
    if !touched.touches_workflows() {
        return Ok(());
    }
    let mut views = vec![&sides.target, &*sides.source];
    views.extend(sides.bases.iter().map(|base| &**base));
    let touches = workflow_touches(touched, &views)?;
    let layout = basis.layout.workflow();
    let (target, source, bases) = open_views(basis)?;
    let participant = WorkflowMergeParticipant {
        layout,
        target: &target,
        source: &source,
        bases: &bases,
        patch: basis.patch.map(|edge| match edge.direction {
            PatchDirection::Compensate => WorkflowPatchUse::Reverted,
            PatchDirection::Forward | PatchDirection::Reapply => WorkflowPatchUse::Applied,
        }),
        target_occurrence: basis.target.lifecycle_incarnation().ordinal(),
    };
    let scopes = group_touches(layout, &touches);
    let scopes = complete_scopes(layout, &[&target, &source], scopes)?;
    let merged = MergedRecords::new(sides, fates, &target, (&draft.intents, &draft.conflicts));
    let decisions = participant.decide(&scopes, &merged)?;
    let mut drafting = WorkflowDraft {
        basis,
        draft,
        sides,
        fates,
        participant: &participant,
    };
    // Every carried record is born before a relation of another scope names it.
    for (scope, decision) in scopes.iter().zip(&decisions) {
        if matches!(decision, WorkflowDecision::Carry) {
            drafting.carry_entities(scope)?;
        }
    }
    for (scope, decision) in scopes.iter().zip(decisions) {
        drafting.settle(scope, decision)?;
    }
    Ok(())
}

/// The target, the source and what both are compared with, as a merge or one
/// commit's change names them.
fn open_views<'a>(
    basis: &DraftBasis<'a>,
) -> Result<(WorkflowView<'a>, WorkflowView<'a>, Vec<WorkflowView<'a>>), Denial> {
    let open = |at| WorkflowView::open(basis.runtime, basis.execution, at);
    let target = open(basis.target.basis().relational_basis())?;
    if let Some(edge) = &basis.patch {
        let source = open(edge.after().basis().relational_basis())?;
        let base = open(edge.before().basis().relational_basis())?;
        return Ok((target, source, vec![base]));
    }
    let source = open(basis.source.basis().relational_basis())?;
    let bases = basis.regions.bases();
    let bases = bases.map(|base| open(base.basis().relational_basis()));
    Ok((target, source, bases.collect::<Result<_, _>>()?))
}

struct WorkflowDraft<'d, 's, 'r, 'a> {
    basis: &'d DraftBasis<'a>,
    draft: &'d mut MergeDraft,
    sides: &'d OpenedSides<'s, 'r>,
    fates: &'d BTreeMap<EntityId, Fate>,
    participant: &'d WorkflowMergeParticipant<'d, 'a>,
}

impl WorkflowDraft<'_, '_, '_, '_> {
    fn settle(&mut self, scope: &WorkflowScope, decision: WorkflowDecision) -> Result<(), Denial> {
        match decision {
            WorkflowDecision::Keep => Ok(()),
            WorkflowDecision::Carry => {
                self.carry_relations(scope)?;
                for (of, change) in self.participant.carried_changes(scope)? {
                    let (workflow, subject) = self.named(of)?;
                    self.draft.changes.push(WorthQuerySemanticChange::Workflow {
                        workflow,
                        subject,
                        change,
                    });
                }
                Ok(())
            }
            WorkflowDecision::Diverged { instance, cause } => {
                let values = WorthQueryConflictValues::WorkflowDiverged(cause);
                self.conflict(instance, Kind::WorkflowDiverged, Some(values))
            }
            WorkflowDecision::Redefined { lineage } => {
                self.conflict(lineage, Kind::BothModified, None)
            }
            WorkflowDecision::EvidenceStale(stale) => self.stale(&stale),
            WorkflowDecision::Refused { of, refusal } => Err(self.refused(of, refusal)?),
        }
    }

    fn stale(&mut self, stale: &WorkflowStaleEvidence) -> Result<(), Denial> {
        let (workflow, subject) = self.named(stale.instance)?;
        let column = stale.field.as_ref().and_then(FieldRef::of);
        let mut conflict = WorthQueryEvidenceConflict {
            cause: stale.cause,
            held_on: stale.held_on,
            bases: Vec::new(),
            target: None,
            source: None,
            secret: None,
        };
        if let Some(column) = &column {
            let read = self.sides.correspondence.in_target(stale.read);
            let sides = self.sides.entity_sides(read, false)?;
            let held = |state: &Option<EntityState>| {
                let state = state.as_ref()?;
                state.fields.get(column).cloned()
            };
            conflict.bases = sides.bases.iter().map(held).collect();
            conflict.target = held(&sides.target);
            conflict.source = held(&sides.source);
            if sides
                .target
                .as_ref()
                .or(sides.source.as_ref())
                .or_else(|| sides.bases.iter().flatten().next())
                .is_some_and(|state| {
                    super::secret_projection::is_secret(self.basis.layout, state.kind, column)
                })
            {
                conflict.secret = Some(super::explained::WorthQuerySecretSides::from_values(
                    std::mem::take(&mut conflict.bases),
                    conflict.target.take(),
                    conflict.source.take(),
                ));
            }
        }
        let subject = Subject::WorkflowEvidence {
            workflow,
            subject,
            read: self.record(stale.read)?,
            column: column
                .as_ref()
                .map(|field| describe::column(self.basis.layout, field)),
        };
        let kind = match stale.cause {
            WorkflowEvidenceCause::GrantChanged => Kind::RebacGrantStale,
            _ => Kind::WorkflowEvidenceStale,
        };
        let conflict = WorthQueryConflictValues::WorkflowEvidence(conflict);
        self.report(subject, kind, Some(conflict));
        Ok(())
    }

    fn refused(&self, of: EntityId, refusal: WorkflowRefusal) -> Result<Denial, Denial> {
        let (workflow, subject) = self.named(of)?;
        Ok(match refusal {
            WorkflowRefusal::OperationUnsettled => {
                Denial::WorkflowOperationUnsettled { workflow, subject }
            }
            WorkflowRefusal::ApprovalUnperformed => {
                Denial::WorkflowApprovalUnperformed { workflow, subject }
            }
            WorkflowRefusal::HistoryCannotRewind => {
                Denial::WorkflowHistoryCannotRewind { workflow, subject }
            }
        })
    }

    /// Write every record of the scope as the source holds it.
    fn carry_entities(&mut self, scope: &WorkflowScope) -> Result<(), Denial> {
        let layout = self.basis.layout.workflow();
        let home = FieldRef::of(&layout.instance.branch_occurrence);
        let home = home.ok_or(Denial::RecordUnreadable)?;
        let occurrence = self.basis.target.lifecycle_incarnation().ordinal();
        for id in &scope.entities {
            let sides = self.sides.entity_sides(*id, false)?;
            match (&sides.target, sides.source) {
                (None, Some(mut born)) => {
                    if sides.birth == Birth::Fresh {
                        let of = scope.named_by().unwrap_or(*id);
                        return Err(self.refused(of, WorkflowRefusal::HistoryCannotRewind)?);
                    }
                    // The merge makes the instance's whole history the target's, so
                    // it runs there.
                    if let Some(held) = born.fields.get_mut(&home) {
                        *held = AspectValue::UInt64(occurrence);
                    }
                    self.draft.intents.create_entity(&born, Birth::Carried);
                }
                (Some(held), Some(source)) => {
                    let fields = held.fields.keys().chain(source.fields.keys());
                    let changed = fields
                        .filter(|field| **field != home)
                        .filter(|field| held.fields.get(field) != source.fields.get(field))
                        .map(|field| (field.clone(), source.fields.get(field).cloned()))
                        .collect();
                    self.draft.intents.update_entity(held, &changed);
                }
                (Some(held), None) => self.draft.intents.delete_entity(held.id),
                (None, None) => {}
            }
        }
        Ok(())
    }

    fn carry_relations(&mut self, scope: &WorkflowScope) -> Result<(), Denial> {
        for id in &scope.relations {
            let sides = self.sides.relation_sides(*id)?;
            match (&sides.target, &sides.source) {
                (None, Some(born)) => {
                    let of = scope.named_by();
                    if sides.birth == Birth::Fresh {
                        let of = of.unwrap_or(born.from);
                        return Err(self.refused(of, WorkflowRefusal::HistoryCannotRewind)?);
                    }
                    for end in [born.from, born.to] {
                        if !self.held_after(end)? {
                            return self.conflict(of.unwrap_or(end), Kind::EndpointRetired, None);
                        }
                    }
                    self.draft.intents.create_relation(born, Birth::Carried);
                }
                (Some(held), Some(moved)) if (held.from, held.to) != (moved.from, moved.to) => {
                    self.draft.intents.retarget_relation(moved);
                }
                (Some(held), None) => self.draft.intents.delete_relation(held),
                (Some(_), Some(_)) | (None, None) => {}
            }
        }
        Ok(())
    }

    /// Whether the target holds a record once the merge is made.
    fn held_after(&self, id: EntityId) -> Result<bool, Denial> {
        Ok(self.draft.intents.creates(id) || self.sides.named_by_value(self.fates, id)?)
    }

    fn conflict(
        &mut self,
        of: EntityId,
        kind: Kind,
        values: Option<WorthQueryConflictValues>,
    ) -> Result<(), Denial> {
        let (workflow, subject) = self.named(of)?;
        self.report(Subject::Workflow { workflow, subject }, kind, values);
        Ok(())
    }

    fn report(&mut self, subject: Subject, kind: Kind, values: Option<WorthQueryConflictValues>) {
        let conflict = WorthQueryMergeConflict::new(subject, kind);
        self.draft.conflicts.push(match values {
            Some(values) => conflict.between(values),
            None => conflict,
        });
    }

    fn named(&self, of: EntityId) -> Result<(String, Option<WorthQueryMergedEntity>), Denial> {
        let names = self.participant.names(of)?;
        let subject = names.as_ref().and_then(|names| names.subject);
        let subject = subject.map(|subject| self.record(subject)).transpose()?;
        Ok((workflow_name(names), subject))
    }

    fn record(&self, id: EntityId) -> Result<WorthQueryMergedEntity, Denial> {
        let in_target = self.sides.correspondence.in_target(id);
        Ok(match self.sides.any_entity(in_target)? {
            Some(held) => describe::entity(self.basis.layout, self.basis.shown, &held),
            None => WorthQueryMergedEntity {
                kind: None,
                key: None,
                identity: Some(id),
            },
        })
    }
}

/// What a workflow's definitions are published under.
pub(super) fn workflow_name(names: Option<WorkflowInstanceNames>) -> String {
    names.and_then(|names| names.workflow).unwrap_or_default()
}
