//! The relations of one merge, once its entities are decided.
mod resolution;
use std::collections::BTreeMap;

use worth_merge_algebra::structural_merge::preserve_parent_child_ownership;
use worth_relational::facade::identity::EntityId;
use worth_relational::facade::lineage::LineageRecordTarget;

use super::change::{WorthQueryRecordChange, WorthQuerySemanticChange};
use super::conflict::{
    WorthQueryConflictKind as Kind, WorthQueryConflictSubject as Subject, WorthQueryMergeConflict,
};
use super::describe;
use super::draft::{DraftBasis, Fate, MergeDraft};
use super::explained::{
    WorthQueryAppliedPolicy, WorthQueryConflictValues, WorthQueryMemberDecision,
};
use super::field_merge::FieldMerge;
use super::intents::Birth;
use super::naming::{NamingDraft, RecordChoice};
use super::opened_sides::OpenedSides;
use super::owned_restorations::OwnedRestorations;
use super::records::RelationState;
use super::regions::TouchedRecords;
use super::relation_payload::PayloadMerge;
use super::relations::{
    reconcile_relation, set_members, EdgeTwin, EdgeTwins, MemberChange, RelationOutcome,
    RelationSides,
};
use super::WorthQueryBranchMergeDenial as Denial;
use crate::domain_computation::primary_graph::schema_layout::PrimaryGraphKindOwner;

/// Draft every touched relation.
pub(super) fn draft_relations<'a, 'basis>(
    basis: &'a DraftBasis<'basis>,
    draft: &'a mut MergeDraft,
    sides: &'a OpenedSides<'a, 'basis>,
    fates: &'a BTreeMap<EntityId, Fate>,
    (touched, naming, owned): (&TouchedRecords, &NamingDraft, &OwnedRestorations),
    fields: &'a FieldMerge<'basis>,
) -> Result<(), Denial> {
    let mut drafting = RelationDraft {
        basis,
        draft,
        sides,
        fates,
        fields,
    };
    let (mut single, mut sets) = (Vec::new(), Vec::new());
    let mut restoring = Vec::new();
    for id in &touched.relations {
        let choice = naming.choice(LineageRecordTarget::Relation(*id));
        if choice == Some(RecordChoice::Target) {
            continue;
        }
        let mut relation = sides.relation_sides(*id)?;
        let Some(kind) = relation.known().map(|state| state.kind) else {
            continue;
        };
        if choice == Some(RecordChoice::Source) {
            if naming.restores(LineageRecordTarget::Relation(*id)) {
                relation.birth = Birth::Fresh;
            }
            drafting.keep_source_lineage(&relation)?;
            continue;
        }
        if let Some(&side) = owned.edges.get(id) {
            restoring.push((relation, side));
            continue;
        }
        if basis.layout.relation_kind_owner(kind) == Some(PrimaryGraphKindOwner::Naming) {
            drafting.single(&relation, None)?;
            continue;
        }
        match basis.policies.set(kind) {
            Some(_) => sets.push(relation),
            None => single.push(relation),
        }
    }
    drafting.restore_owned(restoring)?;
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
    fields: &'a FieldMerge<'basis>,
}

impl RelationDraft<'_, '_> {
    fn single(
        &mut self,
        relation: &RelationSides,
        twin: Option<EdgeTwin<'_>>,
    ) -> Result<(), Denial> {
        let decision = relation.decision(WorthQueryAppliedPolicy::FailOnConflict);
        match reconcile_relation(relation) {
            RelationOutcome::Keep => {
                if let Some(held) = &relation.target {
                    self.keep(held)?;
                    self.payload(relation, held, PayloadMerge::Reconcile)?;
                }
                Ok(())
            }
            RelationOutcome::Create => {
                let born = relation.source.as_ref().expect("the source's relation");
                match twin {
                    None => self.create(born, relation.birth, decision),
                    Some(EdgeTwin::Same) => Ok(()),
                    Some(EdgeTwin::Different(target)) => self.merge_twin(relation, target, born),
                }
            }
            RelationOutcome::Delete => {
                let held = relation.target.as_ref().expect("the target's relation");
                self.delete(held, decision)
            }
            RelationOutcome::Retarget => {
                let moved = relation.source.as_ref().expect("the source's relation");
                if self.endpoint_retired(moved)? {
                    return Ok(());
                }
                self.payload(relation, moved, PayloadMerge::Reconcile)?;
                self.draft.intents.retarget_relation(moved);
                self.changed(moved, WorthQueryRecordChange::Moved, decision)
            }
            RelationOutcome::Conflict(kind) => self.conflict(relation, kind, false, decision),
            RelationOutcome::Disagreed => {
                self.conflict(relation, Kind::BothModified, true, decision)
            }
        }
    }

    fn sets(&mut self, relations: Vec<RelationSides>) -> Result<(), Denial> {
        let bases = self.sides.bases.len();
        for member in set_members(relations) {
            if self.conflicting_payload_removal(&member.adds)? {
                continue;
            }
            let kind = member.edge.0;
            let discipline = self
                .basis
                .policies
                .set(kind)
                .expect("a member's relation is a set");
            let name = describe::relation_name(self.basis.layout, kind);
            // One member may be several adds, of which each side holds its own.
            let mut decision = WorthQueryMemberDecision {
                policy: WorthQueryAppliedPolicy::of_relation(Some(discipline)),
                base: false,
                target: false,
                source: false,
            };
            for add in &member.adds {
                let add = add.decision(decision.policy);
                decision.base |= add.base;
                decision.target |= add.target;
                decision.source |= add.source;
            }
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
                            self.payload(sides, held, PayloadMerge::Reconcile)?;
                        }
                    }
                    for (add, birth) in create {
                        let born = member.adds[add].source.as_ref();
                        self.create(born.expect("an add the source holds"), birth, decision)?;
                    }
                    for add in delete {
                        let held = member.adds[add].target.as_ref();
                        self.delete(held.expect("an add the target holds"), decision)?;
                    }
                }
                MemberChange::Conflict { bases_disagree } => {
                    let kind = Kind::ConcurrentAddRemove;
                    let Some(anchor) = member.adds.first().and_then(RelationSides::known) else {
                        continue;
                    };
                    match self.basis.resolutions.relation(anchor.id) {
                        Some(side) => {
                            for sides in &member.adds {
                                self.apply_side(sides, side)?;
                            }
                        }
                        None => self.report(anchor, kind, bases_disagree, Some(decision))?,
                    }
                }
            }
        }
        Ok(())
    }

    fn conflicting_payload_removal(&mut self, adds: &[RelationSides]) -> Result<bool, Denial> {
        for sides in adds {
            let (held, kind) = match (&sides.target, &sides.source) {
                (Some(held), None) => (held, Kind::ModifyDelete),
                (None, Some(held)) => (held, Kind::DeleteModify),
                _ => continue,
            };
            if sides
                .bases
                .iter()
                .flatten()
                .any(|base| base.fields != held.fields)
            {
                match self.basis.resolutions.relation(held.id) {
                    Some(side) => {
                        for add in adds {
                            self.apply_side(add, side)?;
                        }
                    }
                    None => self.report(held, kind, false, None)?,
                }
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn payload(
        &mut self,
        relation: &RelationSides,
        endpoints: &RelationState,
        posture: PayloadMerge,
    ) -> Result<(), Denial> {
        let named = describe::relation(
            self.basis.layout,
            self.basis.shown,
            endpoints,
            (
                self.sides.any_entity(endpoints.from)?,
                self.sides.any_entity(endpoints.to)?,
            ),
        );
        super::relation_payload::draft(
            self.basis,
            self.draft,
            self.fields,
            relation,
            named,
            posture,
        )
    }

    /// A relation that stays needs the records it joins to stay.
    fn keep(&mut self, held: &RelationState) -> Result<(), Denial> {
        let kept = |id: &EntityId| match self.fates.get(id) {
            Some(Fate::Deleted) => false,
            Some(Fate::Restored) => !self.basis.layout.is_owned_relation_kind(held.kind),
            _ => true,
        };
        if !preserve_parent_child_ownership(kept(&held.from), kept(&held.to)) {
            self.report(held, Kind::EndpointRetired, false, None)?;
        }
        Ok(())
    }

    fn create(
        &mut self,
        born: &RelationState,
        birth: Birth,
        decision: WorthQueryMemberDecision,
    ) -> Result<(), Denial> {
        if self.endpoint_retired(born)? {
            return Ok(());
        }
        self.draft.intents.create_relation(born, birth);
        self.changed(born, WorthQueryRecordChange::Added, decision)
    }

    fn delete(
        &mut self,
        held: &RelationState,
        decision: WorthQueryMemberDecision,
    ) -> Result<(), Denial> {
        self.draft.intents.delete_relation(held);
        self.changed(held, WorthQueryRecordChange::Removed, decision)
    }

    fn endpoint_retired(&mut self, state: &RelationState) -> Result<bool, Denial> {
        for end in [state.from, state.to] {
            if !self.sides.survives(self.fates, end)? {
                self.report(state, Kind::EndpointRetired, false, None)?;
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
        decision: WorthQueryMemberDecision,
    ) -> Result<(), Denial> {
        let Some(state) = relation.known() else {
            return Ok(());
        };
        let selected = self.basis.resolutions.relation(state.id);
        if let (Some(target), Some(source)) = (&relation.target, &relation.source) {
            match selected {
                Some(side) => return self.select_endpoints(relation, target, source, side),
                None => self.payload(relation, target, PayloadMerge::Reconcile)?,
            }
        }
        match selected {
            Some(side) => self.apply_side(relation, side),
            None => self.report(state, kind, bases_disagree, Some(decision)),
        }
    }

    fn report(
        &mut self,
        state: &RelationState,
        kind: Kind,
        bases_disagree: bool,
        decision: Option<WorthQueryMemberDecision>,
    ) -> Result<(), Denial> {
        let ends = (
            self.sides.any_entity(state.from)?,
            self.sides.any_entity(state.to)?,
        );
        let named = describe::relation(self.basis.layout, self.basis.shown, state, ends);
        let subject = Subject::Relation {
            relation: named.identity,
            kind: named.relation,
            from: named.from,
            to: named.to,
        };
        let conflict = WorthQueryMergeConflict::new(subject, kind).parting_bases(bases_disagree);
        let values = decision.map(WorthQueryConflictValues::Member);
        self.draft.conflicts.push(match values {
            Some(values) => conflict.between(values),
            None => conflict,
        });
        Ok(())
    }

    fn changed(
        &mut self,
        state: &RelationState,
        change: WorthQueryRecordChange,
        decision: WorthQueryMemberDecision,
    ) -> Result<(), Denial> {
        let ends = (
            self.sides.any_entity(state.from)?,
            self.sides.any_entity(state.to)?,
        );
        let named = describe::relation(self.basis.layout, self.basis.shown, state, ends);
        if self.basis.shown.is_whole() {
            let (before, after) = match change {
                WorthQueryRecordChange::Added => (None, Some(&state.fields)),
                WorthQueryRecordChange::Removed => (Some(&state.fields), None),
                WorthQueryRecordChange::Moved => (None, None),
            };
            super::relation_payload::describe_changes(
                self.basis.layout,
                &mut self.draft.changes,
                &named,
                before,
                after,
            );
        }
        self.draft.changes.push(WorthQuerySemanticChange::Relation {
            relation: named.relation,
            from: named.from,
            to: named.to,
            change,
            decision: Some(decision),
        });
        Ok(())
    }
}
