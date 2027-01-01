//! Transfer answers only to unchanged, currently disclosed questions.
use std::collections::BTreeMap;
use worth_authz::Ability;
use worth_relational::Resolutions;

use super::merge::{decision, visible};
use super::{Conflict, Error, MergeState, WorthProgram};
use crate::home::Core;
use crate::session::conflict::Entry;
use worth_relational::{MergeConflict as RawConflict, ReadView};

impl<P: WorthProgram> MergeState<P> {
    pub(in super::super) fn refresh_on(
        &self,
        core: &std::sync::Arc<Core>,
    ) -> Result<(Self, Vec<Conflict>), Error> {
        let reader = self.binding.reader;
        let (pair, _) = self.binding.branches()?;
        super::super::merges::require_review(core, reader, pair.target, pair.source)?;
        let work = core.review_work();
        let mut accepted = Resolutions::new();
        let mut prerequisites = Default::default();
        let mut heads = None;
        loop {
            let reviewed =
                core.rel
                    .refresh_merge(self.binding.origin.inner(), reader, &accepted, &work)?;
            let mut next = super::merge_review(
                core,
                reader,
                self.intent.clone(),
                &accepted,
                prerequisites,
                reviewed,
            )?;
            next.signing = self.signing.clone();
            next.ticket = self.ticket;
            let current = next.heads()?;
            if heads.is_some_and(|prior| prior != current) {
                return Err(worth_relational::Error::MergePlanChanged.into());
            }
            heads = Some(current);
            let reopened = next.carry(self)?;
            if next.choices == accepted {
                return Ok((next, reopened));
            }
            if accepted.merged_with(&next.choices) != next.choices {
                return Err(worth_relational::Error::MergePlanChanged.into());
            }
            prerequisites = next.prerequisites();
            accepted = next.choices;
        }
    }

    pub(super) fn carry(&mut self, earlier: &Self) -> Result<Vec<Conflict>, Error> {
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
            let mut choices = Resolutions::new();
            let mut reopened = Vec::new();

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
            let needs_answer =
                |choices: &mut Resolutions, rows: &[&RawConflict]| -> Result<bool, Error> {
                    if !visible(&views, rows)? {
                        return Ok(false);
                    }
                    let Some([target, source]) = prior else {
                        return Ok(true);
                    };
                    let Some(side) = decision(&earlier.choices, rows) else {
                        return Ok(true);
                    };
                    if (target, source) != self.heads()?
                        && let Some(row) = rows.first()
                        && row.edited_side().is_some()
                        && !ReadView::merge_choice_visible(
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

            for (item, entry) in self
                .binding
                .disputes
                .items
                .iter()
                .zip(&self.binding.disputes.entries)
            {
                match entry {
                    Entry::Row(raw) => {
                        if needs_answer(&mut choices, &[raw])? {
                            reopened.push(item.clone());
                        }
                    }
                    Entry::Lifecycle(rows) => {
                        let refs: Vec<&RawConflict> = rows.iter().collect();
                        if needs_answer(&mut choices, &refs)? {
                            reopened.push(item.clone());
                        }
                    }
                    Entry::Derived(dispute) => {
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
                            reopened.push(item.clone());
                        }
                    }
                    Entry::Policy(_) => {}
                }
            }
            Ok((choices, reopened))
        })?;
        if self.choices != choices {
            self.choices = choices;
            self.invalidate_seal();
        }
        Ok(reopened)
    }
}
