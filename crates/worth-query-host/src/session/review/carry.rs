//! Transfer answers only to unchanged, currently disclosed questions.
//! Iterate the receiving review so no earlier handle or withheld dispute
//! can appear in the result.
use super::{
    decision, visible, DerivedConflict, Error, FieldConflict, LifecycleConflict, MergeConflict,
    MergeReview, RawConflict, WorthProgram,
};
use std::collections::BTreeMap;
use worth_authz::Ability;
use worth_relational::Resolutions;

/// Disclosed questions still needing a decision. Each handle belongs to
/// the receiving review and can be used directly with its chooser.
// v2-guard: plain-data
#[derive(Debug, Default)]
pub struct Reopened {
    pub fields: Vec<FieldConflict>,
    pub edges: Vec<MergeConflict>,
    pub lifecycle: Vec<LifecycleConflict>,
    pub derived: Vec<DerivedConflict>,
}

impl<P: WorthProgram> MergeReview<P> {
    /// Rebuild on current heads, replaying only disclosed answers to
    /// unchanged questions. Each additional round must admit a new answer
    /// before it can expose a dependent question.
    pub fn refresh(self) -> Result<(Self, Reopened), Error> {
        self.refresh_on(&self.core()?)
    }

    pub(in super::super) fn refresh_on(
        &self,
        core: &std::sync::Arc<super::Core>,
    ) -> Result<(Self, Reopened), Error> {
        let reader = self.binding.reader;
        let (pair, _) = self.binding.branches()?;
        super::super::merges::require_review(core, reader, pair.target, pair.source)?;
        let work = core.review_work();
        let mut accepted = Resolutions::new();
        let mut prerequisites = Default::default();
        let mut heads = None;
        loop {
            let reviewed = core
                .rel
                .refresh_merge(self.proposal(), reader, &accepted, &work)?;
            let mut next = super::review(core, reader, &accepted, prerequisites, reviewed)?;
            let current = next.heads()?;
            if heads.is_some_and(|prior| prior != current) {
                return Err(worth_relational::Error::MergePlanChanged.into());
            }
            heads = Some(current);
            let reopened = next.carry(self)?;
            if next.choices == accepted {
                return Ok((next, reopened));
            }
            // A disclosure change during replay may withdraw a prerequisite.
            // Each round on this pair of heads must strictly extend the last.
            if accepted.merged_with(&next.choices) != next.choices {
                return Err(worth_relational::Error::MergePlanChanged.into());
            }
            prerequisites = next.prerequisites();
            accepted = next.choices;
        }
    }

    /// Reconsider an earlier review's decisions after a repair, without
    /// changing the saved draft. Only this reader's decisions can transfer.
    /// A different source must include the earlier source head in its
    /// history, with branch read access on the target and both sources.
    pub fn carry(&mut self, earlier: &Self) -> Result<Reopened, Error> {
        let old = &earlier.binding;
        let new = &self.binding;
        if old.home != new.home || old.reader != new.reader {
            return Err(worth_relational::Error::MergePlanChanged.into());
        }
        let (pair, source) = old.branches()?;
        let (current, _) = new.branches()?;
        let same_scope = pair.target == current.target && old.bases == new.bases;
        let fork = (same_scope && pair.source != current.source).then_some(pair.source);
        let (choices, reopened) = self.with_views(fork, |views, earlier_source| {
            let [into, from] = views;
            if earlier.choices != Resolutions::new() || self.choices != Resolutions::new() {
                into.require_on_branch(Ability::Merge)?;
            }
            // Use the bound head, never the old branch's live tip. A missing
            // or unreadable history gives no evidence of a fork.
            let descendant = if let Some(original) = earlier_source {
                original.allows_on_branch(Ability::Enter)?
                    && original.allows_on_branch(Ability::Read)?
                    && into.allows_on_branch(Ability::Read)?
                    && from.allows_on_branch(Ability::Read)?
                    && worth_query_runtime::Unknown::Commit
                        .absent(from.revision(source).map_err(Error::from))?
                        .is_some()
            } else {
                false
            };
            let prior = (same_scope && (pair.source == current.source || descendant))
                .then_some([old.target_head, source]);
            // A saved receiver may since have lost disclosure.
            let mut choices = Resolutions::new();
            let mut reopened = Reopened::default();
            // A later preview can expose a new dispute only after earlier
            // rounds were settled. Preserve those answers from this review
            // under current disclosure, independently of the old plan.
            for row in &new.prerequisites.rows {
                if visible(&views, &[row])?
                    && let Some(side) = self.choices.choice(&row.row_key())
                {
                    into.admit_merge_choices(from, &[row], None)?;
                    choices.choose(row, side);
                }
            }
            for dispute in &new.prerequisites.derived {
                if dispute.visible(&views)?
                    && let Some(choice) = self.choices.derived_choice(dispute)
                {
                    choices.choose_derived(*dispute, choice)?;
                }
            }
            let earlier_rows: BTreeMap<_, _> = old.rows().map(|row| (row.row_key(), row)).collect();
            let mut needs_answer = |rows: &[&RawConflict]| -> Result<bool, Error> {
                if !visible(&views, rows)? {
                    return Ok(false);
                }
                let Some([target, source]) = prior else {
                    return Ok(true);
                };
                let Some(side) = decision(&earlier.choices, rows) else {
                    return Ok(true);
                };
                // Across heads, comparing a lifecycle bundle also depends
                // on aspects outside the disputed keys. Never disclose a
                // hidden edit through whether an answer transferred.
                if (target, source) != self.heads()?
                    && let Some(row) = rows.first()
                    && row.edited_side().is_some()
                    && !super::ReadView::merge_choice_visible(
                        &views,
                        &worth_relational::directory_key(row.entity()),
                    )?
                {
                    return Ok(true);
                }
                for row in rows {
                    if earlier_rows.get(&row.row_key()) != Some(row)
                        || !into.same_merge_row(target, row)?
                        || !from.same_merge_row(source, row)?
                    {
                        return Ok(true);
                    }
                }
                into.admit_merge_choices(from, rows, None)?;
                for row in rows {
                    choices.choose(row, side);
                }
                Ok(false)
            };
            for field in self.field_conflicts() {
                if needs_answer(&[&self.disputes().field(field)?.raw])? {
                    reopened.fields.push(field.clone());
                }
            }
            for edge in self.edge_conflicts() {
                if needs_answer(&[&edge.raw])? {
                    reopened.edges.push(edge.clone());
                }
            }
            for life in self.lifecycle_conflicts() {
                if needs_answer(&self.disputes().bundle(life)?)? {
                    reopened.lifecycle.push(life.clone());
                }
            }
            for derived in self.derived_conflicts() {
                let dispute = &derived.raw;
                if !dispute.visible(&views)? {
                    continue;
                }
                if let Some([target, source]) = prior
                    && let Some(choice) = earlier.choices.derived_choice(dispute)
                    && into.same_derived_inputs(target, dispute)?
                    && from.same_derived_inputs(source, dispute)?
                {
                    choices.choose_derived(*dispute, choice)?;
                } else {
                    reopened.derived.push(derived.clone());
                }
            }
            Ok((choices, reopened))
        })?;
        self.choices = choices;
        Ok(reopened)
    }
}
