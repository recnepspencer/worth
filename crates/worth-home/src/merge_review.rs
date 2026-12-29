//! One Home record per ordered branch pair and reviewer. The two heads
//! bind the choices, never pin history. The saved proposal digest binds the intent and choices.

use super::{proposal::Publication, ApprovalReadiness, BranchIntent, Home, MergeLanding, Receipt};
use crate::{Error, ReleaseFence};
use std::sync::Arc;
use worth_authz::Ability;
use worth_exec::Work;
use worth_id::{BranchMergePair, CommitId, EntityId};
use worth_merge::ApprovalDigest;
use worth_relational::{
    admit, ConflictKind, DbRoot, GatePass, LoggedWrite, MergeReviewRow, PreviewMergeOp, ReadView,
    Reader, Resolutions, RootDelta, Side, WriteRecordsOp,
};

fn heads(
    root: &DbRoot,
    BranchMergePair { target, source }: BranchMergePair,
) -> Result<[CommitId; 2], Error> {
    Ok([root.reference(target)?.head, root.reference(source)?.head])
}

fn resolutions(draft: &MergeReviewRow) -> Result<Resolutions, Error> {
    let mut result = Resolutions::new();
    for (key, source) in &draft.choices {
        result.choose_key(key, if *source { Side::Source } else { Side::Target });
    }
    for &(dispute, reversed) in &draft.derived {
        let [forward, reverse] = dispute.directions();
        result.choose_derived(dispute, if reversed { reverse } else { forward })?;
    }
    Ok(result)
}
impl Home {
    /// Bind only actual conflict choices from the submitted preview. Do the three-way review off
    /// the writer lane, then recheck both heads and disclosure on the root that will receive the
    /// Home write. `expected` pairs both exact heads with the preview digest.
    pub fn save_merge_review_choices(
        &self,
        pair: BranchMergePair,
        reader: Reader,
        choices: &Resolutions,
        intent: &BranchIntent,
        expected: ([CommitId; 2], ApprovalDigest),
        work: &Work,
    ) -> Result<(MergeLanding, ApprovalReadiness), Error> {
        let preview = admit::<PreviewMergeOp>(&self.shared.admission)?;
        let root = self.root()?;
        let views = self.views_of(&root, pair, reader)?;
        let (draft, landing, readiness) =
            self.release_after(ReleaseFence::Views(&[&views.0, &views.1]), None, || {
                if heads(&root, pair)? != expected.0 {
                    return Err(Error::MergePlanChanged);
                }
                self.review_draft(
                    (&preview, work),
                    &root,
                    pair,
                    (reader, &views),
                    choices,
                    intent,
                    expected.1,
                )
            })?;
        let key = MergeReviewRow::base(pair).with_item(reader.principal());
        let row = draft.cell()?;
        let pass = admit::<WriteRecordsOp>(&self.shared.admission)?;
        self.publish_home(&pass, self.lanes(&[])?, |now, limits| {
            let views = self.views_of(now, pair, reader)?;
            limits.grant(now, views.0.audience())?;
            limits.grant(now, views.1.audience())?;
            if heads(now, pair)? != draft.heads || !self.can_review(now, &views, &draft)? {
                return Err(Error::MergePlanChanged);
            }
            Ok(Some((
                RootDelta::transaction(Vec::new(), vec![LoggedWrite::authored(key, Some(row))]),
                None,
            )))
        })?
        .into_result()?;
        Ok((landing, readiness))
    }
    /// Reconstruct the submitted choices from conflicts this reader can
    /// discover, using one pinned root throughout.
    fn review_draft(
        &self,
        preview: (&GatePass<PreviewMergeOp>, &Work),
        root: &Arc<DbRoot>,
        pair: BranchMergePair,
        (reader, views): (Reader, &(ReadView, ReadView)),
        choices: &Resolutions,
        intent: &BranchIntent,
        expected: ApprovalDigest,
    ) -> Result<(MergeReviewRow, MergeLanding, ApprovalReadiness), Error> {
        let mut accepted = Resolutions::new();
        let mut selected = Vec::new();
        let mut derived = Vec::new();
        let mut answered = Vec::new();
        let seen = Some((reader, views));
        let publication = Publication::new(
            intent,
            None,
            crate::proposal::Route::Merge(Some(self.review_basis(root, pair)?)),
        );
        let mut review = self.reviewed(preview, root, pair, (&accepted, &publication), seen)?;
        // A parent choice can expose a second conflict on a holder or
        // endpoint. Each round must add a new submitted subject, so at
        // most one disclosed preview per submitted choice can be needed.
        loop {
            let before = selected.len() + derived.len();
            for conflict in &review.landing.preview.conflicts {
                let key = &conflict.row_key();
                if conflict.kind() != ConflictKind::Law
                    && accepted.choice(key).is_none()
                    && let Some(side) = choices.choice(key)
                {
                    accepted.choose(conflict, side);
                    answered.push(*conflict);
                    selected.push((*key, side == Side::Source));
                }
            }
            for dispute in &review.landing.preview.derived {
                if accepted.derived_choice(dispute).is_none()
                    && let Some(choice) = choices.derived_choice(dispute)
                {
                    accepted.choose_derived(*dispute, choice)?;
                    derived.push((*dispute, choice.reversed()));
                }
            }
            if selected.len() + derived.len() == before {
                return Err(Error::MergePlanChanged);
            }
            review = self.reviewed(preview, root, pair, (&accepted, &publication), seen)?;
            if accepted == *choices {
                break;
            }
        }
        if review.landing.preview.proposal.digest() != expected {
            return Err(Error::MergePlanChanged);
        }
        let readiness = self.readiness_of(
            root,
            pair,
            &mut review,
            (reader, reader.principal()),
            preview.1,
        )?;
        // The candidate and readiness reflect the final plan. Restore the
        // actual questions from each round only for the reviewer's handles.
        review.landing.preview.conflicts.extend(answered);
        review
            .landing
            .preview
            .derived
            .extend(derived.iter().map(|(d, _)| *d));
        let draft = MergeReviewRow {
            heads: heads(root, pair)?,
            digest: expected,
            choices: selected,
            derived,
        };
        Ok((draft, review.landing, readiness))
    }
    /// No draft and newly withheld choices answer alike.
    /// Rebuild the proposal and readiness on the same root as the draft.
    /// Only release an answer, including refusals, through both views.
    pub fn resume_merge_review(
        &self,
        pair: BranchMergePair,
        reader: Reader,
        intent: &BranchIntent,
        work: &Work,
    ) -> Result<Option<(Resolutions, MergeLanding, ApprovalReadiness)>, Error> {
        let pass = admit::<PreviewMergeOp>(&self.shared.admission)?;
        let root = self.root()?;
        let key = MergeReviewRow::base(pair).with_item(reader.principal());
        let Some(row) = root.home_rows.get(&key)? else {
            return Ok(None);
        };
        let draft = MergeReviewRow::decode(row.cell())?;
        let views = self.views_of(&root, pair, reader)?;
        let fence = ReleaseFence::Views(&[&views.0, &views.1]);
        self.release_after(fence, None, || {
            if heads(&root, pair)? != draft.heads {
                return Err(Error::MergePlanChanged);
            }
            if !self.can_review(&root, &views, &draft)? {
                return Ok(None);
            }
            let choices = resolutions(&draft)?;
            let (_, landing, readiness) = self.review_draft(
                (&pass, work),
                &root,
                pair,
                (reader, &views),
                &choices,
                intent,
                draft.digest,
            )?;
            Ok(Some((choices, landing, readiness)))
        })
    }
    /// Forget only this principal's record, including one no longer readable.
    pub fn discard_merge_review(
        &self,
        pair: BranchMergePair,
        reviewer: EntityId,
    ) -> Result<Receipt, Error> {
        let pass = admit::<WriteRecordsOp>(&self.shared.admission)?;
        let key = MergeReviewRow::base(pair).with_item(reviewer);
        self.publish_home(&pass, self.lanes(&[])?, |root, _| {
            if root.home_rows.get(&key)?.is_none() {
                return Ok::<_, Error>(None);
            }
            Ok(Some((
                RootDelta::transaction(Vec::new(), vec![LoggedWrite::authored(key, None)]),
                None,
            )))
        })?
        .into_result()
    }
    fn can_review(
        &self,
        root: &Arc<DbRoot>,
        (target, source): &(ReadView, ReadView),
        draft: &MergeReviewRow,
    ) -> Result<bool, Error> {
        for view in [target, source] {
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
        for (key, _) in &draft.choices {
            if !ReadView::merge_choice_visible(&[target, source], key)? {
                return Ok(false);
            }
        }
        for (dispute, _) in &draft.derived {
            if !dispute.visible(&[target, source])? {
                return Ok(false);
            }
        }
        Ok(true)
    }
}
