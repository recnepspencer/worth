//! The relations of one merge, once its entities are decided.
use std::collections::BTreeMap;

use worth_relational::facade::identity::EntityId;

use super::change::{WorthQueryRecordChange, WorthQuerySemanticChange};
use super::conflict::{
    WorthQueryConflictKind as Kind, WorthQueryConflictSubject as Subject, WorthQueryMergeConflict,
};
use super::describe;
use super::draft::{DraftBasis, Fate, MergeDraft};
use super::intents::Birth;
use super::opened_sides::OpenedSides;
use super::records::RelationState;
use super::regions::TouchedRecords;
use super::relations::{
    reconcile_relation, set_members, EdgeTwin, EdgeTwins, MemberChange, RelationOutcome,
    RelationSides,
};
use super::WorthQueryBranchMergeDenial as Denial;

/// Draft every touched relation.
pub(super) fn draft_relations<'a, 'basis>(
    basis: &'a DraftBasis<'basis>,
    draft: &'a mut MergeDraft,
    sides: &'a OpenedSides<'a, 'basis>,
    fates: &'a BTreeMap<EntityId, Fate>,
    touched: &TouchedRecords,
) -> Result<(), Denial> {
    let mut drafting = RelationDraft {
        basis,
        draft,
        sides,
        fates,
    };
    let (mut single, mut sets) = (Vec::new(), Vec::new());
    for id in &touched.relations {
        let relation = sides.relation_sides(*id)?;
        let Some(kind) = relation.known().map(|state| state.kind) else {
            continue;
        };
        match basis.policies.set(kind) {
            Some(_) => sets.push(relation),
            None => single.push(relation),
        }
    }
    let twins = EdgeTwins::find(&single);
    for (place, relation) in single.iter().enumerate() {
        drafting.single(relation, twins.of(place))?;
    }
    drafting.sets(sets)
}

struct RelationDraft<'a, 'basis> {
    basis: &'a DraftBasis<'basis>,
    draft: &'a mut MergeDraft,
    sides: &'a OpenedSides<'a, 'basis>,
    fates: &'a BTreeMap<EntityId, Fate>,
}

impl RelationDraft<'_, '_> {
    fn single(&mut self, relation: &RelationSides, twin: Option<EdgeTwin>) -> Result<(), Denial> {
        match reconcile_relation(relation) {
            RelationOutcome::Keep => {
                if let Some(held) = &relation.target {
                    self.keep(held)?;
                }
                Ok(())
            }
            RelationOutcome::Create => {
                let born = relation.source.as_ref().expect("the source's relation");
                match twin {
                    None => self.create(born, relation.birth),
                    Some(EdgeTwin::Same) => Ok(()),
                    Some(EdgeTwin::Different) => {
                        self.report(born, Kind::CreateCreateIdentity, false)
                    }
                }
            }
            RelationOutcome::Delete => {
                self.delete(relation.target.as_ref().expect("the target's relation"))
            }
            RelationOutcome::Retarget => {
                let moved = relation.source.as_ref().expect("the source's relation");
                if self.endpoint_retired(moved)? {
                    return Ok(());
                }
                self.draft.intents.retarget_relation(moved);
                self.changed(moved, WorthQueryRecordChange::Moved)
            }
            RelationOutcome::Conflict(kind) => self.conflict(relation, kind, false),
            RelationOutcome::Disagreed => self.conflict(relation, Kind::BothModified, true),
        }
    }

    fn sets(&mut self, relations: Vec<RelationSides>) -> Result<(), Denial> {
        let bases = self.sides.bases.len();
        for member in set_members(relations) {
            let kind = member.edge.0;
            let discipline = self
                .basis
                .policies
                .set(kind)
                .expect("a member's relation is a set");
            let name = describe::relation_name(self.basis.layout, kind);
            let change = match &self.sides.patch {
                Some(edge) => member.patched(edge, discipline, &name)?,
                None => member.reconcile(discipline, bases, &name)?,
            };
            match change {
                MemberChange::Settled { create, delete } => {
                    for (add, sides) in member.adds.iter().enumerate() {
                        if let Some(held) = &sides.target
                            && !delete.contains(&add)
                        {
                            self.keep(held)?;
                        }
                    }
                    for (add, birth) in create {
                        let born = member.adds[add].source.as_ref();
                        self.create(born.expect("an add the source holds"), birth)?;
                    }
                    for add in delete {
                        let held = member.adds[add].target.as_ref();
                        self.delete(held.expect("an add the target holds"))?;
                    }
                }
                MemberChange::Conflict { bases_disagree } => {
                    self.conflict(&member.adds[0], Kind::ConcurrentAddRemove, bases_disagree)?;
                }
            }
        }
        Ok(())
    }

    /// A relation that stays needs the records it joins to stay.
    fn keep(&mut self, held: &RelationState) -> Result<(), Denial> {
        let retired = |id: &EntityId| self.fates.get(id) == Some(&Fate::Deleted);
        if retired(&held.from) || retired(&held.to) {
            self.report(held, Kind::EndpointRetired, false)?;
        }
        Ok(())
    }

    fn create(&mut self, born: &RelationState, birth: Birth) -> Result<(), Denial> {
        if self.endpoint_retired(born)? {
            return Ok(());
        }
        self.draft.intents.create_relation(born, birth);
        self.changed(born, WorthQueryRecordChange::Added)
    }

    fn delete(&mut self, held: &RelationState) -> Result<(), Denial> {
        self.draft.intents.delete_relation(held);
        self.changed(held, WorthQueryRecordChange::Removed)
    }

    fn endpoint_retired(&mut self, state: &RelationState) -> Result<bool, Denial> {
        for end in [state.from, state.to] {
            if !self.sides.survives(self.fates, end)? {
                self.report(state, Kind::EndpointRetired, false)?;
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn conflict(
        &mut self,
        relation: &RelationSides,
        kind: Kind,
        bases_disagree: bool,
    ) -> Result<(), Denial> {
        match relation.known() {
            Some(state) => self.report(&state.clone(), kind, bases_disagree),
            None => Ok(()),
        }
    }

    fn report(
        &mut self,
        state: &RelationState,
        kind: Kind,
        bases_disagree: bool,
    ) -> Result<(), Denial> {
        let ends = (
            self.sides.any_entity(state.from)?,
            self.sides.any_entity(state.to)?,
        );
        let named = describe::relation(self.basis.layout, self.basis.shown, state, ends);
        self.draft.conflicts.push(WorthQueryMergeConflict {
            subject: Subject::Relation {
                relation: named.identity,
                kind: named.relation,
                from: named.from,
                to: named.to,
            },
            kind,
            bases_disagree,
        });
        Ok(())
    }

    fn changed(
        &mut self,
        state: &RelationState,
        change: WorthQueryRecordChange,
    ) -> Result<(), Denial> {
        let ends = (
            self.sides.any_entity(state.from)?,
            self.sides.any_entity(state.to)?,
        );
        let named = describe::relation(self.basis.layout, self.basis.shown, state, ends);
        self.draft.changes.push(WorthQuerySemanticChange::Relation {
            relation: named.relation,
            from: named.from,
            to: named.to,
            change,
        });
        Ok(())
    }
}
