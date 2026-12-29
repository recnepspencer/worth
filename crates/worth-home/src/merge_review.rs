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

fn resolutions(draft: &MergeReviewRow) -> Resolutions {
    let mut result = Resolutions::new();
    for (key, source) in &draft.choices {
        result.choose_key(key, if *source { Side::Source } else { Side::Target });
    }
    for &(dispute, source) in &draft.derived {
        result.choose_derived(dispute, if source { Side::Source } else { Side::Target });
    }
    result
}
impl Home {
    /// Bind only actual conflict choices from the submitted preview. Do the three-way review off
    /// the writer lane, then recheck both heads and disclosure on the root that will receive the
    /// Home write. `expected` pairs the exact target head with the preview digest.
    pub fn save_merge_review_choices(
        &self,
        pair: BranchMergePair,
        reader: Reader,
        choices: &Resolutions,
        intent: &BranchIntent,
        expected: (CommitId, ApprovalDigest),
        work: &Work,
    ) -> Result<Receipt, Error> {
        let preview = admit::<PreviewMergeOp>(&self.shared.admission)?;
        let draft = self.review_draft((&preview, work), pair, reader, choices, intent, expected)?;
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
        .into_result()
    }
    /// Reconstruct the submitted choices from conflicts this reader can
    /// discover, using one pinned root throughout.
    fn review_draft(
        &self,
        preview: (&GatePass<PreviewMergeOp>, &Work),
        pair: BranchMergePair,
        reader: Reader,
        choices: &Resolutions,
        intent: &BranchIntent,
        (target_head, expected): (CommitId, ApprovalDigest),
    ) -> Result<MergeReviewRow, Error> {
        let root = self.root()?;
        let bound = heads(&root, pair)?;
        let mut accepted = Resolutions::new();
        let mut selected = Vec::new();
        let mut derived = Vec::new();
        let views = self.views_of(&root, pair, reader)?;
        let seen = Some((reader, &views));
        let publication = Publication::new(intent, None, crate::proposal::Route::Merge(None));
        let mut review = self.reviewed(preview, &root, pair, (&accepted, &publication), seen)?;
        let [into, from] = bound;
        // A source-pinned proposal can survive an unrelated target advance.
        // Saved choices still require the exact two heads the caller saw.
        let head = &root.head(pair.target)?.snapshot.rows;
        let contribution = (review.plan.1.as_slice(), head, &review.visible);
        if target_head != into
            || publication
                .proposal(root.home, pair, (into, from), choices, Some(contribution))?
                .digest()
                != expected
        {
            return Err(Error::MergePlanChanged);
        }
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
                    selected.push((*key, side == Side::Source));
                }
            }
            for dispute in &review.landing.preview.derived {
                if accepted.derived_choice(dispute).is_none()
                    && let Some(side) = choices.derived_choice(dispute)
                {
                    accepted.choose_derived(*dispute, side);
                    derived.push((*dispute, side == Side::Source));
                }
            }
            if selected.len() + derived.len() == before {
                return Err(Error::MergePlanChanged);
            }
            if accepted == *choices {
                break;
            }
            review = self.reviewed(preview, &root, pair, (&accepted, &publication), seen)?;
        }
        Ok(MergeReviewRow {
            heads: bound,
            digest: expected,
            choices: selected,
            derived,
        })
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
            let choices = resolutions(&draft);
            let publication = Publication::new(intent, None, crate::proposal::Route::Merge(None));
            let mut review = self.reviewed(
                (&pass, work),
                &root,
                pair,
                (&choices, &publication),
                Some((reader, &views)),
            )?;
            if review.landing.preview.proposal.digest() != draft.digest {
                return Err(Error::MergePlanChanged);
            }
            let readiness =
                self.readiness_of(&root, pair, &mut review, (reader, reader.principal()), work)?;
            Ok(Some((choices, review.landing, readiness)))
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
