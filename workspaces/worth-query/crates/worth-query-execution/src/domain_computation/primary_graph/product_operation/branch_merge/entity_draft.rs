//! The entities of one merge, as every base agreed they change.
use std::collections::{BTreeMap, BTreeSet};

use worth_merge_algebra::reconciler::FieldOutcome;
use worth_relational::facade::identity::EntityId;

use super::change::{WorthQueryRecordChange, WorthQuerySemanticChange};
use super::conflict::{
    WorthQueryConflictKind as Kind, WorthQueryConflictSubject as Subject, WorthQueryMergeConflict,
    WorthQueryMergedEntity,
};
use super::describe;
use super::draft::{DraftBasis, Fate, MergeDraft};
use super::entities::{AgreedOutcome, EntityMerge, EntityOutcome, EntitySides};
use super::explained::{
    base_values, values, WorthQueryAppliedPolicy, WorthQueryConflictValues,
    WorthQueryMergeDecision, WorthQueryRecordValues,
};
use super::field_merge::{merged_value, take_field, MergedField};
use super::intents::Birth;
use super::policies::{ColumnPolicy, FieldRef};
use super::records::{referenced, EntityState};
use super::resolution::WorthQueryResolvedSide;
use super::resolution_choice::WorthQueryLifecycleResolution as Lifecycle;
use super::WorthQueryBranchMergeDenial as Denial;

pub(super) struct EntityDraft<'a, 'basis, 'merge> {
    pub(super) basis: &'a DraftBasis<'basis>,
    pub(super) draft: &'a mut MergeDraft,
    pub(super) fates: &'a mut BTreeMap<EntityId, Fate>,
    pub(super) merge: &'a EntityMerge<'merge>,
}

impl EntityDraft<'_, '_, '_> {
    pub(super) fn apply(
        &mut self,
        mut sides: EntitySides,
        outcome: AgreedOutcome,
    ) -> Result<(), Denial> {
        let known = [&sides.target, &sides.source]
            .into_iter()
            .chain(&sides.bases)
            .flatten()
            .next();
        let Some(named) =
            known.map(|state| describe::entity(self.basis.layout, self.basis.shown, state))
        else {
            return Ok(());
        };
        let (outcome, parted) = match outcome {
            AgreedOutcome::Agreed(outcome, parted) => (outcome, parted),
            AgreedOutcome::Disagreed => {
                self.conflict(named, &sides, Kind::BothModified, true);
                return Ok(());
            }
        };
        let outcome = self.resolve_lifecycle(&mut sides, outcome);
        match outcome {
            EntityOutcome::Keep => {}
            EntityOutcome::Create => {
                let born = sides.source.expect("only a source record is created");
                if sides.birth == Birth::Fresh
                    && born.fields.keys().any(|field| {
                        super::secret_projection::is_secret(self.basis.layout, born.kind, field)
                    })
                {
                    return Err(Denial::NotAdmissible);
                }
                self.create(named, sides.target_id, &born, sides.birth);
            }
            EntityOutcome::Delete => {
                self.draft.intents.delete_entity(sides.target_id);
                self.fates.insert(sides.target_id, Fate::Deleted);
                let held = sides.target.expect("only a target record is deleted");
                self.lifecycle(
                    named,
                    WorthQueryRecordChange::Removed,
                    values(self.basis.layout, &held),
                );
            }
            EntityOutcome::Conflict(kind) => self.conflict(named, &sides, kind, false),
            EntityOutcome::Fields(fields) => {
                return self.fields(&named, &sides, fields, &parted);
            }
        }
        Ok(())
    }

    pub(super) fn restore_parent(
        &mut self,
        mut sides: EntitySides,
        side: WorthQueryResolvedSide,
    ) -> Result<(), Denial> {
        match side {
            WorthQueryResolvedSide::Target if sides.source.is_none() => Ok(()),
            WorthQueryResolvedSide::Source if sides.target.is_none() => {
                sides.birth = Birth::Fresh;
                self.keep_source_lineage(sides)
            }
            WorthQueryResolvedSide::Target | WorthQueryResolvedSide::Source => {
                let outcome = self.merge.reconcile(&sides)?;
                self.apply(sides, outcome)
            }
        }
    }

    fn resolve_lifecycle(&self, sides: &mut EntitySides, outcome: EntityOutcome) -> EntityOutcome {
        let direction = match outcome {
            EntityOutcome::Conflict(kind @ (Kind::ModifyDelete | Kind::DeleteModify)) => kind,
            other => return other,
        };
        let Some(choice) = self.basis.resolutions.lifecycle(sides.target_id) else {
            return EntityOutcome::Conflict(direction);
        };
        use worth_merge_algebra::lifecycle_resolution::{resolve_modify_delete, LifecycleEdit};
        match resolve_modify_delete(
            sides.target.is_some(),
            sides.source.is_some(),
            choice == Lifecycle::AcceptDelete,
        ) {
            Some(LifecycleEdit::KeepTarget) => EntityOutcome::Keep,
            Some(LifecycleEdit::DeleteTarget) => EntityOutcome::Delete,
            Some(LifecycleEdit::RestoreSource) => {
                sides.birth = Birth::Fresh;
                EntityOutcome::Create
            }
            None => EntityOutcome::Conflict(direction),
        }
    }

    /// A naming resolution selects the record held by the chosen lineage.
    pub(super) fn keep_source_lineage(&mut self, sides: EntitySides) -> Result<(), Denial> {
        let outcome = match (&sides.target, &sides.source) {
            (None, None) => EntityOutcome::Keep,
            (None, Some(_)) => EntityOutcome::Create,
            (Some(_), None) => EntityOutcome::Delete,
            (Some(target), Some(source)) => EntityOutcome::Fields(
                target
                    .fields
                    .keys()
                    .chain(source.fields.keys())
                    .cloned()
                    .map(|field| (field, FieldOutcome::Source))
                    .collect(),
            ),
        };
        self.apply(sides, AgreedOutcome::Agreed(outcome, BTreeSet::new()))
    }

    /// Report a record whose unique keys are those of several others.
    pub(super) fn ambiguous(&mut self, sides: &EntitySides) {
        let Some(born) = sides.target.as_ref().or(sides.source.as_ref()) else {
            return;
        };
        let named = describe::entity(self.basis.layout, self.basis.shown, born);
        self.fates.insert(sides.target_id, Fate::Created);
        self.conflict(named, sides, Kind::CreateCreateIdentity, false);
    }

    fn create(
        &mut self,
        named: WorthQueryMergedEntity,
        id: EntityId,
        born: &EntityState,
        birth: Birth,
    ) {
        let referring = |(field, id)| {
            let subject = Subject::Field {
                entity: named.clone(),
                column: describe::column(self.basis.layout, field),
            };
            (subject, id)
        };
        self.draft
            .references
            .extend(born.references().map(referring));
        self.draft.intents.create_entity(born, birth);
        let fate = match birth {
            Birth::Carried => Fate::Created,
            Birth::Fresh => Fate::Restored,
        };
        self.fates.insert(id, fate);
        self.lifecycle(
            named,
            WorthQueryRecordChange::Added,
            values(self.basis.layout, born),
        );
    }

    fn lifecycle(
        &mut self,
        entity: WorthQueryMergedEntity,
        change: WorthQueryRecordChange,
        values: WorthQueryRecordValues,
    ) {
        self.draft.changes.push(WorthQuerySemanticChange::Entity {
            entity,
            change,
            values,
        });
    }

    fn conflict(
        &mut self,
        entity: WorthQueryMergedEntity,
        sides: &EntitySides,
        kind: Kind,
        bases_disagree: bool,
    ) {
        let subject = Subject::EntityLifecycle { entity };
        let conflict = WorthQueryMergeConflict::new(subject, kind)
            .parting_bases(bases_disagree)
            .between(WorthQueryConflictValues::Record {
                bases: base_values(
                    self.basis.layout,
                    self.basis.shown,
                    sides.comparison_bases(),
                ),
                target: sides
                    .target
                    .as_ref()
                    .map(|state| values(self.basis.layout, state)),
                source: sides
                    .source
                    .as_ref()
                    .map(|state| values(self.basis.layout, state)),
            });
        self.draft.conflicts.push(conflict);
    }

    /// How the merge decided one field, and between what.
    fn decision(
        &self,
        sides: &EntitySides,
        field: &FieldRef,
        policy: ColumnPolicy,
    ) -> Result<WorthQueryMergeDecision, Denial> {
        let held = |state: &Option<EntityState>| {
            let state = state.as_ref()?;
            state.fields.get(field).cloned()
        };
        let bases = sides.comparison_bases();
        let policy = WorthQueryAppliedPolicy::of_column(policy);
        let counter = match policy {
            WorthQueryAppliedPolicy::MonotonicCounter if self.basis.shown.is_whole() => {
                Some(self.merge.counter_terms(sides, field)?)
            }
            _ => None,
        };
        let mut decision = WorthQueryMergeDecision {
            policy,
            bases: bases.iter().map(held).collect(),
            target: held(&sides.target),
            source: held(&sides.source),
            counter,
            secret: None,
        };
        if sides.target.as_ref().is_some_and(|target| {
            super::secret_projection::is_secret(self.basis.layout, target.kind, field)
        }) {
            decision.secret = Some(super::explained::WorthQuerySecretSides::from_values(
                std::mem::take(&mut decision.bases),
                decision.target.take(),
                decision.source.take(),
            ));
        }
        Ok(decision.show(self.basis.shown))
    }

    fn fields(
        &mut self,
        named: &WorthQueryMergedEntity,
        sides: &EntitySides,
        fields: BTreeMap<FieldRef, FieldOutcome>,
        parted: &BTreeSet<FieldRef>,
    ) -> Result<(), Denial> {
        let (Some(target), Some(source)) = (&sides.target, &sides.source) else {
            unreachable!("a field outcome has both sides");
        };
        // Two records no base holds were each created.
        let created_apart = sides.comparison_bases().iter().all(Option::is_none);
        let mut changed = BTreeMap::new();
        for (field, outcome) in fields {
            let column = describe::column(self.basis.layout, &field);
            let merged = match outcome {
                _ if parted.contains(&field) => Err((Kind::BothModified, true)),
                FieldOutcome::BothModified if sides.base_disputes(&field) => {
                    Err((Kind::BothModified, true))
                }
                FieldOutcome::BothModified if created_apart => {
                    Err((Kind::CreateCreateIdentity, false))
                }
                FieldOutcome::BothModified => Err((Kind::BothModified, false)),
                decided => Ok(merged_value(
                    self.basis.policies.column(target.kind, &field),
                    &field,
                    target.fields.get(&field),
                    source.fields.get(&field),
                    decided,
                )?),
            };
            let subject = Subject::Field {
                entity: named.clone(),
                column: column.clone(),
            };
            let chosen = self.basis.resolutions.field(target.id, column.locator());
            let merged = match (merged, chosen) {
                (Err(_), Some(WorthQueryResolvedSide::Target)) => Ok(MergedField::Unchanged),
                (Err(_), Some(WorthQueryResolvedSide::Source)) => Ok(take_field(
                    target.fields.get(&field),
                    source.fields.get(&field),
                )),
                (merged, _) => merged,
            };
            let merged = if target.id != source.id
                && matches!(&merged, Ok(MergedField::Set(Some(_))))
                && super::secret_projection::is_secret(self.basis.layout, target.kind, &field)
            {
                Err((Kind::CreateCreateIdentity, false))
            } else {
                merged
            };
            let after = match merged {
                Ok(MergedField::Unchanged) => continue,
                Ok(MergedField::Set(after)) => after,
                Err((kind, bases_disagree)) => {
                    let policy = self.basis.policies.column(target.kind, &field);
                    let decision = self.decision(sides, &field, policy)?;
                    let conflict = WorthQueryMergeConflict::new(subject, kind)
                        .parting_bases(bases_disagree)
                        .between(WorthQueryConflictValues::Field(decision));
                    self.draft.conflicts.push(conflict);
                    continue;
                }
            };
            let policy = self.basis.policies.column(target.kind, &field);
            let decision = self.decision(sides, &field, policy)?;
            if let Some(id) = after.as_ref().and_then(referenced) {
                self.draft.references.push((subject, id));
            }
            self.draft.changes.push(describe::field_change(
                self.basis.layout,
                target.kind,
                named.clone(),
                &field,
                (target.fields.get(&field), after.as_ref()),
                Some(decision),
            ));
            changed.insert(field, after);
        }
        self.draft.intents.update_entity(target, &changed);
        Ok(())
    }
}
