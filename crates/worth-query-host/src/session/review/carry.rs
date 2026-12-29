//! Transfer answers only to unchanged, currently disclosed questions.
//! Iterate the receiving review so no earlier handle or withheld dispute
//! can appear in the result.
use super::{
    decision, visible, DerivedConflict, Error, FieldConflict, LifecycleConflict, MergeConflict,
    MergeResolutions, MergeReview, RawConflict, WorthProgram,
};
use std::collections::BTreeMap;
use worth_authz::Ability;
use worth_relational::Resolutions;

/// Choices issued by the receiving review, and its remaining questions.
// v2-guard: plain-data
pub struct Carried<P: WorthProgram> {
    pub choices: MergeResolutions<P>,
    pub reopened: Reopened,
}

impl<P: WorthProgram> std::fmt::Debug for Carried<P> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Carried")
            .field("reopened", &self.reopened)
            .finish_non_exhaustive()
    }
}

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
    /// Reconsider an earlier review's decisions after a repair, without
    /// changing the saved draft. Only this reader's decisions can transfer.
    /// A different source must include the earlier source head in its
    /// history, with branch read access on the target and both sources.
    pub fn carry(
        &self,
        earlier: &Self,
        choices: &MergeResolutions<P>,
    ) -> Result<Carried<P>, Error> {
        earlier.bound(choices)?;
        let old = &choices.binding;
        let new = &self.base.binding;
        if old.home != new.home || old.reader != new.reader {
            return Err(worth_relational::Error::MergePlanChanged.into());
        }
        let (pair, source) = old.branches()?;
        let (current, _) = new.branches()?;
        let same_scope = pair.target == current.target && old.bases == new.bases;
        let fork = (same_scope && pair.source != current.source).then_some(pair.source);
        self.with_views(&self.base, fork, |views, earlier_source| {
            let [into, from] = views;
            into.require_on_branch(Ability::Merge)?;
            // Use the bound head, never the old branch's live tip. A missing
            // or unreadable history gives no evidence of a fork.
            let descendant = if let Some(original) = earlier_source {
                original.allows_on_branch(Ability::Enter)?
                    && original.allows_on_branch(Ability::Read)?
                    && into.allows_on_branch(Ability::Read)?
                    && from.allows_on_branch(Ability::Read)?
                    && crate::Unknown::Commit
                        .absent(from.revision(source).map_err(Error::from))?
                        .is_some()
            } else {
                false
            };
            let prior = (same_scope && (pair.source == current.source || descendant))
                .then_some([old.target_head, source]);
            let mut result = Carried {
                // The receiver may itself be a saved draft whose choices
                // have since lost disclosure. Start with its binding only.
                choices: MergeResolutions::issued(new.clone(), Resolutions::new()),
                reopened: Reopened::default(),
            };
            // A later preview can expose a new dispute only after earlier
            // rounds were settled. Preserve those answers from this review
            // under current disclosure, independently of the old plan.
            for row in &new.prerequisites.rows {
                if visible(&views, &[row])?
                    && let Some(side) = self.base.choices.choice(&row.row_key())
                {
                    into.admit_merge_choices(from, &[row], None)?;
                    result.choices.choices.choose(row, side);
                }
            }
            for dispute in &new.prerequisites.derived {
                if dispute.visible(&views)?
                    && let Some(choice) = self.base.choices.derived_choice(dispute)
                {
                    result.choices.choices.choose_derived(*dispute, choice)?;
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
                let Some(side) = decision(&choices.choices, rows) else {
                    return Ok(true);
                };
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
                    result.choices.choices.choose(row, side);
                }
                Ok(false)
            };
            for field in self.field_conflicts() {
                if needs_answer(&[&self.disputes().field(field)?.raw])? {
                    result.reopened.fields.push(field.clone());
                }
            }
            for edge in self.edge_conflicts() {
                if needs_answer(&[&edge.raw])? {
                    result.reopened.edges.push(edge.clone());
                }
            }
            for life in self.lifecycle_conflicts() {
                if needs_answer(&self.disputes().bundle(life)?)? {
                    result.reopened.lifecycle.push(life.clone());
                }
            }
            for derived in self.derived_conflicts() {
                let dispute = &derived.raw;
                if !dispute.visible(&views)? {
                    continue;
                }
                if let Some([target, source]) = prior
                    && let Some(choice) = choices.choices.derived_choice(dispute)
                    && into.same_derived_inputs(target, dispute)?
                    && from.same_derived_inputs(source, dispute)?
                {
                    result.choices.choices.choose_derived(*dispute, choice)?;
                } else {
                    result.reopened.derived.push(derived.clone());
                }
            }
            Ok(result)
        })
    }
}
