//! One Home record per ordered branch pair and reviewer. The two heads
//! bind the choices, never pin history. Only keys and sides are persisted.

use std::sync::Arc;

use worth_authz::Ability;
use worth_id::{BranchId, CommitId, EntityId};
use worth_merge::MergePlanDigest;

use super::{Home, Receipt};
use crate::commit::{DbRoot, RootDelta};
use crate::git::{ConflictKind, Resolutions, Side};
use crate::lifecycle::{admit, GatePass, PreviewMergeOp, WriteRecordsOp};
use crate::rows::{ClusterSpec, LoggedWrite, MergeReviewRow, RowKey, PRESENCE};
use crate::view::{DisclosedLookup, ReadView, Reader};
use crate::Error;

type Pair = (BranchId, BranchId);
type Choices = [(RowKey, bool)];

fn heads(root: &DbRoot, (target, source): Pair) -> Result<[CommitId; 2], Error> {
    Ok([root.reference(target)?.head, root.reference(source)?.head])
}

fn resolutions(choices: &Choices) -> Resolutions {
    let mut result = Resolutions::new();
    for (key, source) in choices {
        result.choose_key(key, if *source { Side::Source } else { Side::Target });
    }
    result
}

impl Home {
    /// Bind only actual conflict choices from the submitted preview. Do
    /// the three-way review off the writer lane, then recheck both heads
    /// and disclosure on the root that will receive the Home write.
    pub fn save_merge_review_choices(
        &self,
        pair: Pair,
        reader: Reader,
        choices: &Resolutions,
        expected: MergePlanDigest,
    ) -> Result<Receipt, Error> {
        let preview = admit::<PreviewMergeOp>(&self.shared.admission)?;
        let draft = self.review_draft(&preview, pair, reader, choices, expected)?;
        let key = MergeReviewRow::base(pair).with_item(reader.principal());
        let row = draft.cell()?;
        let pass = admit::<WriteRecordsOp>(&self.shared.admission)?;
        self.publish_home(&pass, self.lanes(&[])?, |now| {
            if heads(now, pair)? != draft.heads
                || !self.can_review(now, pair, reader, &draft.choices)?
            {
                return Err(Error::MergePlanChanged);
            }
            Ok(Some((
                RootDelta::Home {
                    writes: vec![LoggedWrite::authored(key, Some(row))],
                    effects: Vec::new(),
                },
                None,
            )))
        })?
        .into_result()
    }

    /// Reconstruct the submitted choices from conflicts this reader can
    /// discover, using one pinned root throughout.
    fn review_draft(
        &self,
        preview: &GatePass<PreviewMergeOp>,
        pair: Pair,
        reader: Reader,
        choices: &Resolutions,
        expected: MergePlanDigest,
    ) -> Result<MergeReviewRow, Error> {
        let root = self.root()?;
        let bound = heads(&root, pair)?;
        let mut accepted = Resolutions::new();
        let mut selected = Vec::new();
        let mut review = self.reviewed(preview, &root, pair, &accepted, Some(reader))?;
        let [into, from] = bound;
        let digest = if self.shared.graphs.get().is_some() {
            self.reviewed(preview, &root, pair, choices, Some(reader))?
                .plan
                .2
        } else {
            choices
                .plan(root.home, into, from, &review.plan.1)?
                .digest()
        };
        if digest != expected {
            return Err(Error::MergePlanChanged);
        }
        // A parent choice can expose a second conflict on a holder or
        // endpoint. Each round must add a new submitted subject, so at
        // most one disclosed preview per submitted choice can be needed.
        loop {
            let before = selected.len();
            for conflict in &review.landing.preview.conflicts {
                let key = &conflict.key;
                if conflict.kind() != ConflictKind::Law
                    && accepted.choice(key).is_none()
                    && let Some(side) = choices.choice(key)
                {
                    accepted.choose(conflict, side);
                    selected.push((*key, side == Side::Source));
                }
            }
            if selected.len() == before {
                return Err(Error::MergePlanChanged);
            }
            if accepted == *choices {
                break;
            }
            review = self.reviewed(preview, &root, pair, &accepted, Some(reader))?;
        }
        Ok(MergeReviewRow {
            heads: bound,
            choices: selected,
        })
    }

    /// No draft, different heads and newly withheld choices answer alike.
    /// The returned digest seals exactly these choices on this root.
    pub fn resume_merge_review(
        &self,
        pair: Pair,
        reader: Reader,
    ) -> Result<Option<(Resolutions, MergePlanDigest)>, Error> {
        let _pass = admit::<PreviewMergeOp>(&self.shared.admission)?;
        let root = self.root()?;
        let key = MergeReviewRow::base(pair).with_item(reader.principal());
        let Some(row) = root.home_rows.get(&key)? else {
            return Ok(None);
        };
        let draft = MergeReviewRow::decode(row.cell())?;
        if heads(&root, pair)? != draft.heads
            || !self.can_review(&root, pair, reader, &draft.choices)?
        {
            return Ok(None);
        }
        let choices = resolutions(&draft.choices);
        let digest = if self.shared.graphs.get().is_some() {
            self.reviewed(&_pass, &root, pair, &choices, Some(reader))?
                .plan
                .2
        } else {
            self.plan(&root, pair.0, pair.1, &choices)?.3
        };
        Ok(Some((choices, digest)))
    }

    /// Forget only this principal's record, including one no longer readable.
    pub fn discard_merge_review(&self, pair: Pair, reviewer: EntityId) -> Result<Receipt, Error> {
        let pass = admit::<WriteRecordsOp>(&self.shared.admission)?;
        let key = MergeReviewRow::base(pair).with_item(reviewer);
        self.publish_home(&pass, self.lanes(&[])?, |root| {
            if root.home_rows.get(&key)?.is_none() {
                return Ok::<_, Error>(None);
            }
            Ok(Some((
                RootDelta::Home {
                    writes: vec![LoggedWrite::authored(key, None)],
                    effects: Vec::new(),
                },
                None,
            )))
        })?
        .into_result()
    }

    fn can_review(
        &self,
        root: &Arc<DbRoot>,
        pair: Pair,
        reader: Reader,
        choices: &Choices,
    ) -> Result<bool, Error> {
        let (target, source) = self.views_of(root, pair, reader)?;
        for view in [&target, &source] {
            if !view.allows_on_branch(Ability::Enter)? || !view.allows_on_branch(Ability::Read)? {
                return Ok(false);
            }
        }
        let actor = ReadView::at(
            self.shared.schema.clone(),
            root.clone(),
            target.audience().with_purpose(None),
            None,
        )?;
        if !actor.allows_on_branch(Ability::Merge)? && !actor.allows_on_branch(Ability::Approve)? {
            return Ok(false);
        }
        for (key, _) in choices {
            if !visible([&target, &source], key)? {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

/// Every endpoint where it stands, including both ends of an edge. A
/// delete has no row on one side. Whole-row choices need the whole shape.
fn visible(views: [&ReadView; 2], key: &RowKey) -> Result<bool, Error> {
    if crate::naming::is_lineage_row(key) {
        return super::blind::lineage_visible(key, views, true);
    }
    let endpoints = ClusterSpec::of(key)?.endpoints.of(key);
    if endpoints == [None, None] {
        return Ok(false);
    }
    for entity in endpoints.into_iter().flatten() {
        let mut stands = false;
        for view in views {
            if view.rows().placement(entity)?.is_none() {
                continue;
            }
            stands = true;
            let observed = view.disclose(|disclosure| {
                let DisclosedLookup::Visible(at) = view.locate_in(entity, disclosure)? else {
                    return Ok(false);
                };
                if key.bundled() && key.aspect() != PRESENCE {
                    view.schema
                        .aspect(key.aspect())?
                        .observed_by(disclosure, at.row())
                } else {
                    Ok(view
                        .schema
                        .observes_subject(disclosure, at.row())?
                        .is_some())
                }
            })?;
            if !observed {
                return Ok(false);
            }
        }
        if !stands {
            return Ok(false);
        }
    }
    Ok(true)
}
