//! One Home record per ordered branch pair and reviewer. The two heads
//! bind the choices, never pin history. Only keys and sides are persisted.

use std::sync::Arc;

use worth_authz::Ability;
use worth_id::{BranchId, CommitId, EntityId, SchemaAspectId};
use worth_merge::MergePlanDigest;

use super::{Home, Receipt};
use crate::commit::{DbRoot, RootDelta};
use crate::git::{ConflictKind, Resolutions, Side};
use crate::lifecycle::{admit, PreviewMergeOp, WriteRecordsOp};
use crate::rows::{
    ClusterSpec, Draft, LoggedWrite, MergeReviewRow, RowKey, SystemCluster, PRESENCE,
};
use crate::view::{DisclosedLookup, ReadView, Reader};
use crate::Error;

type Pair = (BranchId, BranchId);
type Choices = [(RowKey, bool)];

// Records aspects 0 and 1 hold ordinary records and reference markers.
// Both full-width branch ids fit in one EntityId, without hashing.
fn base((target, source): Pair) -> RowKey {
    let bytes = (u128::from(source.get()) << 64) | u128::from(target.get());
    RowKey::system(
        SystemCluster::Records,
        EntityId::from_le_bytes(bytes.to_le_bytes()),
        SchemaAspectId::new(2),
    )
}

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
        let root = self.root()?;
        let bound = heads(&root, pair)?;
        let review = self.reviewed(&preview, &root, pair, &Resolutions::new(), Some(reader))?;
        let [into, from] = bound;
        let digest = choices
            .plan(root.home, into, from, &review.plan.1)?
            .digest();
        if digest != expected {
            return Err(Error::MergePlanChanged);
        }
        let selected: Vec<_> = review
            .landing
            .preview
            .conflicts
            .iter()
            .filter(|conflict| conflict.kind() != ConflictKind::Law)
            .filter_map(|conflict| {
                choices
                    .choice(&conflict.key)
                    .map(|side| (conflict.key, side == Side::Source))
            })
            .collect();
        if selected.is_empty() || resolutions(&selected) != *choices {
            return Err(Error::MergePlanChanged);
        }
        let key = base(pair).with_item(reader.principal());
        let draft = MergeReviewRow {
            heads: bound,
            choices: selected,
        };
        let row = draft.cell()?;
        let pass = admit::<WriteRecordsOp>(&self.shared.admission)?;
        self.publish_home(&pass, &self.lanes(&[])?, |now| {
            if heads(now, pair)? != bound || !self.can_review(now, pair, reader, &draft.choices)? {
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

    /// No draft, different heads and newly withheld choices answer alike.
    /// The returned digest seals exactly these choices on this root.
    pub fn resume_merge_review(
        &self,
        pair: Pair,
        reader: Reader,
    ) -> Result<Option<(Resolutions, MergePlanDigest)>, Error> {
        let _pass = admit::<PreviewMergeOp>(&self.shared.admission)?;
        let root = self.root()?;
        let key = base(pair).with_item(reader.principal());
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
        let (_, _, _, digest) = self.plan(&root, pair.0, pair.1, &choices)?;
        Ok(Some((choices, digest)))
    }

    /// Forget only this principal's record, including one no longer readable.
    pub fn discard_merge_review(&self, pair: Pair, reviewer: EntityId) -> Result<Receipt, Error> {
        let pass = admit::<WriteRecordsOp>(&self.shared.admission)?;
        let key = base(pair).with_item(reviewer);
        self.publish_home(&pass, &self.lanes(&[])?, |root| {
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

/// Track the entire pair range so a racing save cannot survive a merge.
pub(super) fn retire(home: &mut Draft, pair: Pair) -> Result<(), Error> {
    let mut keys = Vec::new();
    home.scan(&base(pair).items_range(), |key, _| keys.push(*key))?;
    for key in keys {
        home.delete(key)?;
    }
    Ok(())
}

/// A fast-forward publishes Home writes directly under the same fence.
pub(super) fn retired(root: &DbRoot, pair: Pair) -> Result<Vec<LoggedWrite>, Error> {
    let mut writes = Vec::new();
    root.home_rows.scan(&base(pair).items_range(), |key, _| {
        writes.push(LoggedWrite::authored(*key, None));
    })?;
    Ok(writes)
}
