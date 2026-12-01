//! The entities of one merge, as every base agreed they change.
use std::collections::{BTreeMap, BTreeSet};

use worth_foundational::facade::AspectValue;
use worth_merge_algebra::reconciler::FieldOutcome;
use worth_relational::facade::identity::EntityId;

use super::change::{WorthQueryRecordChange, WorthQuerySemanticChange};
use super::conflict::{
    WorthQueryConflictKind as Kind, WorthQueryConflictSubject as Subject, WorthQueryMergeConflict,
    WorthQueryMergedEntity,
};
use super::counters::count;
use super::describe;
use super::draft::{DraftBasis, Fate, MergeDraft};
use super::entities::{AgreedOutcome, EntityOutcome, EntitySides};
use super::intents::Birth;
use super::policies::FieldRef;
use super::records::{referenced, EntityState};
use super::WorthQueryBranchMergeDenial as Denial;

pub(super) struct EntityDraft<'a, 'basis> {
    pub(super) basis: &'a DraftBasis<'basis>,
    pub(super) draft: &'a mut MergeDraft,
    pub(super) fates: &'a mut BTreeMap<EntityId, Fate>,
}

impl EntityDraft<'_, '_> {
    pub(super) fn apply(
        &mut self,
        sides: EntitySides,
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
                self.conflict(named, Kind::BothModified, true);
                return Ok(());
            }
        };
        match outcome {
            EntityOutcome::Keep => {}
            EntityOutcome::Create => {
                let born = sides.source.expect("only a source record is created");
                self.create(named, sides.target_id, &born, sides.birth);
            }
            EntityOutcome::Delete => {
                self.draft.intents.delete_entity(sides.target_id);
                self.fates.insert(sides.target_id, Fate::Deleted);
                self.lifecycle(named, WorthQueryRecordChange::Removed);
            }
            EntityOutcome::Conflict(kind) => self.conflict(named, kind, false),
            EntityOutcome::Fields(fields) => {
                return self.fields(&named, &sides, fields, &parted);
            }
        }
        Ok(())
    }

    /// Report a record whose unique keys are those of several others.
    pub(super) fn ambiguous(&mut self, sides: &EntitySides) {
        let Some(born) = sides.target.as_ref().or(sides.source.as_ref()) else {
            return;
        };
        let named = describe::entity(self.basis.layout, self.basis.shown, born);
        self.fates.insert(sides.target_id, Fate::Created);
        self.conflict(named, Kind::CreateCreateIdentity, false);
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
                column: describe::column(field),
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
        self.lifecycle(named, WorthQueryRecordChange::Added);
    }

    fn lifecycle(&mut self, entity: WorthQueryMergedEntity, change: WorthQueryRecordChange) {
        self.draft
            .changes
            .push(WorthQuerySemanticChange::Entity { entity, change });
    }

    fn conflict(&mut self, entity: WorthQueryMergedEntity, kind: Kind, bases_disagree: bool) {
        self.draft.conflicts.push(WorthQueryMergeConflict {
            subject: Subject::EntityLifecycle { entity },
            kind,
            bases_disagree,
        });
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
        let created_apart = sides.bases.iter().all(Option::is_none);
        let mut changed = BTreeMap::new();
        for (field, outcome) in fields {
            let column = describe::column(&field);
            let merged = match outcome {
                _ if parted.contains(&field) => Err((Kind::BothModified, true)),
                FieldOutcome::BothModified if created_apart => {
                    Err((Kind::CreateCreateIdentity, false))
                }
                FieldOutcome::BothModified => Err((Kind::BothModified, false)),
                decided => Ok(self.merged_value((target, source), &field, decided)?),
            };
            let subject = Subject::Field {
                entity: named.clone(),
                column: column.clone(),
            };
            let after = match merged {
                Ok(MergedField::Unchanged) => continue,
                Ok(MergedField::Set(after)) => after,
                Err((kind, bases_disagree)) => {
                    self.draft.conflicts.push(WorthQueryMergeConflict {
                        subject,
                        kind,
                        bases_disagree,
                    });
                    continue;
                }
            };
            if let Some(id) = after.as_ref().and_then(referenced) {
                self.draft.references.push((subject, id));
            }
            self.draft.changes.push(WorthQuerySemanticChange::Field {
                entity: named.clone(),
                column,
                before: target.fields.get(&field).cloned(),
                after: after.clone(),
            });
            changed.insert(field, after);
        }
        self.draft.intents.update_entity(target, &changed);
        Ok(())
    }

    fn merged_value(
        &self,
        (target, source): (&EntityState, &EntityState),
        field: &FieldRef,
        outcome: FieldOutcome,
    ) -> Result<MergedField, Denial> {
        let policy = self.basis.policies.column(target.kind, field);
        match outcome {
            FieldOutcome::Target => Ok(MergedField::Unchanged),
            FieldOutcome::Source if source.fields.get(field) == target.fields.get(field) => {
                Ok(MergedField::Unchanged)
            }
            FieldOutcome::Source => Ok(MergedField::Set(source.fields.get(field).cloned())),
            FieldOutcome::Count(merged) if count(target.fields.get(field))? == merged => {
                Ok(MergedField::Unchanged)
            }
            FieldOutcome::Count(merged) => {
                let value = policy.counter.and_then(|counter| counter.value(merged));
                let value = value.ok_or(Denial::RecordUnreadable)?;
                Ok(MergedField::Set(Some(value)))
            }
            FieldOutcome::CounterOutOfRange => Err(Denial::CounterOverflow {
                field: field.field.as_str().to_owned(),
            }),
            FieldOutcome::HistoryUnavailable => Err(Denial::HistoryUnavailable),
            FieldOutcome::AsymmetricComparator => {
                let (policy, _) = policy.comparator.expect("a comparator answered");
                Err(Denial::AsymmetricComparator { policy })
            }
            FieldOutcome::BothModified
            | FieldOutcome::Members(_)
            | FieldOutcome::ConcurrentAddRemove
            | FieldOutcome::SetRemovalForbidden => {
                unreachable!("a conflict is reported above, and a column is never a set")
            }
        }
    }
}

enum MergedField {
    Unchanged,
    Set(Option<AspectValue>),
}
