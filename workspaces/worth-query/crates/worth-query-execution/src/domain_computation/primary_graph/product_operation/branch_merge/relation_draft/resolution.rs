//! Apply a chosen relation state through the same draft intents as reconciliation.
use super::super::resolution::WorthQueryResolvedSide;
use super::*;

impl RelationDraft<'_, '_> {
    pub(super) fn keep_source_lineage(&mut self, relation: &RelationSides) -> Result<(), Denial> {
        let decision = relation.decision(WorthQueryAppliedPolicy::FailOnConflict);
        match (&relation.target, &relation.source) {
            (None, None) => Ok(()),
            (None, Some(source)) => self.create(source, relation.birth, decision),
            (Some(target), None) => self.delete(target, decision),
            (Some(target), Some(source)) if target == source => self.keep(target),
            (Some(_), Some(source)) => {
                if self.endpoint_retired(source)? {
                    return Ok(());
                }
                let target = relation
                    .target
                    .as_ref()
                    .expect("both sides hold the relation");
                self.payload(relation, source, PayloadMerge::TakeSource)?;
                if super::super::relations::edge(target) != super::super::relations::edge(source) {
                    self.draft.intents.retarget_relation(source);
                    self.changed(source, WorthQueryRecordChange::Moved, decision)?;
                }
                Ok(())
            }
        }
    }

    pub(super) fn select_endpoints(
        &mut self,
        relation: &RelationSides,
        target: &RelationState,
        source: &RelationState,
        side: WorthQueryResolvedSide,
    ) -> Result<(), Denial> {
        let selected = match side {
            WorthQueryResolvedSide::Target => target,
            WorthQueryResolvedSide::Source => source,
        };
        if self.endpoint_retired(selected)? {
            return Ok(());
        }
        self.payload(relation, selected, PayloadMerge::Reconcile)?;
        if super::super::relations::edge(target) != super::super::relations::edge(selected) {
            self.draft.intents.retarget_relation(selected);
            let decision = relation.decision(WorthQueryAppliedPolicy::FailOnConflict);
            self.changed(selected, WorthQueryRecordChange::Moved, decision)?;
        }
        Ok(())
    }

    pub(super) fn restore_owned(
        &mut self,
        relation: &mut RelationSides,
        side: WorthQueryResolvedSide,
    ) -> Result<(), Denial> {
        let selected = match side {
            WorthQueryResolvedSide::Target => relation.target.as_ref(),
            WorthQueryResolvedSide::Source => relation.source.as_ref(),
        };
        let state = selected.ok_or(Denial::OwnedParentMissing)?;
        let choice = self.basis.resolutions.relation(state.id);
        if choice.is_some_and(|explicit| explicit != side) {
            return Err(Denial::OwnedParentMissing);
        }
        if !preserve_parent_child_ownership(
            self.sides.survives(self.fates, state.from)?,
            self.sides.survives(self.fates, state.to)?,
        ) {
            return Err(Denial::OwnedParentMissing);
        }
        if relation.target.is_none() {
            relation.birth = Birth::Fresh;
        }
        self.apply_side(relation, side)
    }

    pub(super) fn apply_side(
        &mut self,
        relation: &RelationSides,
        side: WorthQueryResolvedSide,
    ) -> Result<(), Denial> {
        match side {
            WorthQueryResolvedSide::Target => match &relation.target {
                Some(target) => self.keep(target),
                None => Ok(()),
            },
            WorthQueryResolvedSide::Source
                if relation.target.is_none() && relation.bases.iter().any(Option::is_some) =>
            {
                match &relation.source {
                    Some(source) => self.create(
                        source,
                        Birth::Fresh,
                        relation.decision(WorthQueryAppliedPolicy::FailOnConflict),
                    ),
                    None => Ok(()),
                }
            }
            WorthQueryResolvedSide::Source => self.keep_source_lineage(relation),
        }
    }

    pub(super) fn merge_twin(
        &mut self,
        incoming: &RelationSides,
        target: &RelationState,
        source: &RelationState,
    ) -> Result<(), Denial> {
        self.keep(target)?;
        let twin = RelationSides {
            target: Some(target.clone()),
            source: Some(source.clone()),
            bases: incoming.bases.clone(),
            birth: incoming.birth,
            seen: true,
            patched: incoming.patched,
        };
        self.payload(&twin, target, PayloadMerge::ConcurrentBirth)
    }
}
