//! History through a view: which commits changed a row, and what changed
//! between two commits — both only as far as the audience may see.

use std::collections::BTreeSet;
use std::ops::ControlFlow;

use worth_authz::{DisclosedRow, Disclosure, FieldAccess, RowRef};
use worth_id::{CommitId, EntityId, SchemaAspectId};
use worth_merge::MergeAdvance;

use super::fields::disclosable;
use super::lookup::DisclosedLookup;
use super::{ReadView, WatchFootprint};
use crate::git::CommitNode;
use crate::rows::{aspect_key, directory_key, RowKey, RowSpace, Scope, RESERVED_CLUSTERS};
use crate::Error;

/// One visible aspect row that differs between two commits; the presence
/// aspect ([`PRESENCE`](crate::PRESENCE), no fields) differs exactly where
/// the entity was inserted or removed as the audience sees it.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RowDiff {
    pub entity: EntityId,
    pub aspect: SchemaAspectId,
    pub before: Option<DisclosedRow>,
    pub after: Option<DisclosedRow>,
}

/// For one entity and aspect, placement decides disclosure. Compare only
/// the resulting fields, keeping a visible presence (an empty slice)
/// distinct from a hidden or absent row.
fn observed_change(before: Option<&DisclosedRow>, after: Option<&DisclosedRow>) -> bool {
    before.map(DisclosedRow::fields) != after.map(DisclosedRow::fields)
}

impl ReadView {
    /// Select this commit or an ancestor, sharing the answer's head fence
    /// and disclosure evidence. On a merge candidate the target commit
    /// selects its published rows, still fenced by the candidate.
    /// The snapshot pin retains blobs only along
    /// this history, even if the branch later disappears.
    pub fn revision(&self, commit: CommitId) -> Result<Self, Error> {
        if commit == self.commit() {
            let mut revision = self.share();
            if self.merged {
                revision.selected = self.root.commit(commit)?;
            }
            return Ok(revision);
        }
        if self.root.graph.advance(self.commit(), commit)?.0 != MergeAdvance::UpToDate {
            return Err(Error::UnknownCommit(commit));
        }
        Ok(Self {
            selected: self.root.commit(commit)?,
            ..self.share()
        })
    }

    /// The commits on this view's first-parent history whose write changed
    /// `aspect` of `entity` as the audience sees it, newest first, at most
    /// `limit`. A write that changes only withheld fields is not listed,
    /// nor one that only sets or clears them.
    pub fn why_changed(
        &self,
        entity: EntityId,
        aspect: SchemaAspectId,
        limit: usize,
    ) -> Result<Vec<CommitId>, Error> {
        let DisclosedLookup::Visible(at) = self.locate(entity)? else {
            return Ok(Vec::new());
        };
        let directory = directory_key(entity);
        let mut key = Some(at.key(aspect));
        let project = |commit: &CommitNode| {
            self.disclose_commit(commit, |disclosure| {
                self.observed_aspect(&commit.snapshot.rows, disclosure, entity, aspect)
            })
        };
        let mut found = Vec::new();
        let mut node = Some(self.selected.clone());
        while let Some(commit) = node.filter(|_| found.len() < limit) {
            let parent = self.first_parent(&commit)?;
            let writes = commit.writes.load()?;
            let wrote = |key| writes.binary_search_by_key(&key, |write| write.key).is_ok();
            let placed = wrote(directory);
            if placed || key.is_some_and(wrote) {
                let before = parent.as_deref().map(project).transpose()?.flatten();
                let after = project(&commit)?;
                if observed_change(before.as_ref(), after.as_ref())
                    && (after.is_some() || self.visible_clear(&commit, entity, aspect)?)
                {
                    found.push(commit.id);
                }
            }
            if placed && let Some(parent) = &parent {
                key = parent
                    .snapshot
                    .rows
                    .placement(entity)?
                    .map(|at| aspect_key(at, entity, aspect));
            }
            node = parent;
        }
        Ok(found)
    }

    /// A visible clear consumes a history slot. A loss of access does not.
    fn visible_clear(
        &self,
        commit: &CommitNode,
        entity: EntityId,
        aspect: SchemaAspectId,
    ) -> Result<bool, Error> {
        self.disclose_commit(commit, |d| {
            self.observes_aspect((&commit.snapshot.rows, d), entity, aspect, false)
        })
    }

    /// Could this audience observe the aspect at this snapshot's placement?
    /// An absent or hidden entity provides no evidence of a visible clear.
    /// Never infer a placement from a row disclosed on another side.
    pub(super) fn observes_aspect(
        &self,
        (rows, disclosure): (&RowSpace, &Disclosure<'_>),
        entity: EntityId,
        aspect: SchemaAspectId,
        secrets_only: bool,
    ) -> Result<bool, Error> {
        let Some(at) = rows.placement(entity)? else {
            return Ok(false);
        };
        let shape = self.shape(aspect)?;
        let row = disclosure.row(RowRef::new(entity, at.scope), &shape)?;
        Ok(row.is_visible()
            && ((!secrets_only && shape.is_empty())
                || (0..shape.len()).any(|i| match row.field_access(i) {
                    FieldAccess::Revealable => true,
                    FieldAccess::Observed => !secrets_only,
                    FieldAccess::Withheld | FieldAccess::Sealed => false,
                })))
    }

    /// The aspect rows whose disclosed projection differs from the view
    /// `from` to this one; a change to withheld fields only is not one.
    /// `from` may read any commit of any branch of this home, so an undo,
    /// a redo and a switch of branch each answer what differs between the
    /// two commits, including rows whose visibility alone changes. Each side is
    /// disclosed as its own view discloses it, so nothing `from`'s
    /// audience could not see there is told through this view's rights.
    /// Refused unless `from` is of this home and of this view's principal
    /// and purpose.
    pub fn diff_from(&self, from: &ReadView) -> Result<Vec<RowDiff>, Error> {
        let mut diffs = Vec::new();
        self.diff_from_within(from, None, usize::MAX, &mut |diff| {
            diffs.push(diff);
            Ok(())
        })?;
        Ok(diffs)
    }

    /// Hands each row [`Self::diff_from`] answers to `visit`, unless more
    /// than `limit` rows differ as the audience sees them: then it visits
    /// nothing and answers `false`. The bound counts disclosed diffs only,
    /// so how much was written to rows the audience may not see never
    /// decides whether it is crossed (S8): two worlds differing only in
    /// hidden writes answer alike. At most `limit` diffs are buffered.
    /// A supplied footprint restricts both disclosure and the limit to
    /// the watched aspects and their rows' presence changes.
    pub fn diff_from_within(
        &self,
        from: &ReadView,
        footprint: Option<&WatchFootprint>,
        limit: usize,
        visit: &mut dyn FnMut(RowDiff) -> Result<(), Error>,
    ) -> Result<bool, Error> {
        let keys = self.differing(from, |key| footprint.is_none_or(|watch| watch.covers(key)))?;
        let (old, new) = (from.rows(), self.rows());
        let mut disclosed = Vec::new();
        let flow = from.disclose(|before| {
            self.disclose(|after| {
                self.visit_diffs((before, after), (old, new), keys, &mut |diff| {
                    if disclosed.len() == limit {
                        return Ok(ControlFlow::Break(()));
                    }
                    disclosed.push(diff);
                    Ok(ControlFlow::Continue(()))
                })
            })
        })?;
        if flow.is_break() {
            return Ok(false);
        }
        disclosed.into_iter().try_for_each(visit)?;
        Ok(true)
    }

    /// The entities with a row [`Self::diff_from`] answers that
    /// `footprint` covers, ascending, unless more than `limit` of them
    /// differ: then `None`. Rows it does not cover are neither disclosed
    /// nor counted, so neither another table's rows nor an unwatched field
    /// costs anything, and an entity counts once however many of its
    /// aspects differ. Only disclosed diffs count, so how much was written
    /// to rows the audience may not see never decides whether the bound is
    /// crossed (S8). Refused as [`Self::diff_from`] is.
    pub fn changed_rows_within(
        &self,
        from: &ReadView,
        footprint: &WatchFootprint,
        limit: usize,
    ) -> Result<Option<Vec<EntityId>>, Error> {
        let keys = self.differing(from, |key| footprint.covers(key))?;
        let (old, new) = (from.rows(), self.rows());
        let mut entities = BTreeSet::new();
        let flow = from.disclose(|before| {
            self.disclose(|after| {
                self.visit_diffs((before, after), (old, new), keys, &mut |diff| {
                    entities.insert(diff.entity);
                    Ok(match entities.len() > limit {
                        true => ControlFlow::Break(()),
                        false => ControlFlow::Continue(()),
                    })
                })
            })
        })?;
        Ok(flow.is_continue().then(|| entities.into_iter().collect()))
    }

    /// The program rows that may differ from the view `from` to this one:
    /// every one written between them, and every aspect of an entity that
    /// moved, whose move re-decides them all, written or not. Refused
    /// unless `from` is of this home and of this view's principal and
    /// purpose.
    fn differing(
        &self,
        from: &ReadView,
        include: impl Fn(&RowKey) -> bool,
    ) -> Result<BTreeSet<(EntityId, SchemaAspectId)>, Error> {
        let (old, new) = (from.rows(), self.rows());
        let same_filter = self.same_filter(from)?;
        if same_filter || super::diff_scope::incremental_eligible(self, from)? {
            let (rows, entered) = old.diff(new)?;
            self.note_entered(entered);
            if let Some(affected) =
                super::diff_scope::affected_entities(self, from, &rows, same_filter)?
            {
                let mut aspects =
                    changed_aspects((old, new), rows.into_iter().map(|row| row.key), &include)?;
                super::diff_scope::entity_aspects((old, new), &affected, include, &mut aspects)?;
                return Ok(aspects);
            }
        }
        // A different home-tier filter or large propagation can expose or hide
        // any unchanged bundle; fall back to scanning application clusters.
        let mut keys = BTreeSet::new();
        let first = RowKey::cluster_range(Scope::Branch, 0);
        let last = RowKey::cluster_range(Scope::Branch, RESERVED_CLUSTERS - 1);
        let application = *first.start()..=*last.end();
        for rows in [old, new] {
            rows.scan(&application, |key, _| {
                if include(key) {
                    keys.insert((key.entity(), key.aspect()));
                }
            })?;
        }
        Ok(keys)
    }

    /// Refuse unrelated audiences before comparing either rows or edges.
    /// Equal filters disclose unchanged data alike at equal placements.
    pub(super) fn same_filter(&self, from: &Self) -> Result<bool, Error> {
        let (ours, theirs) = (self.audience, from.audience);
        if self.root.home != from.root.home
            || ours.principal() != theirs.principal()
            || ours.purpose() != theirs.purpose()
        {
            return Err(Error::ForeignView);
        }
        if self.branch == from.branch
            && self.certified
            && from.certified
            && self.relation_epoch() == from.relation_epoch()
            && self.posture()? == from.posture()?
        {
            return Ok(true);
        }
        let bases = (self.disclosure_basis()?, from.disclosure_basis()?);
        Ok(matches!(bases, (Some(a), Some(b)) if a == b))
    }

    /// Look up a logical aspect at this side's own placement, including
    /// when it occupies a different physical key on another side.
    pub(super) fn observed_aspect(
        &self,
        rows: &RowSpace,
        disclosure: &Disclosure<'_>,
        entity: EntityId,
        aspect: SchemaAspectId,
    ) -> Result<Option<DisclosedRow>, Error> {
        if self.schema.measured(aspect) {
            return Ok(None);
        }
        let Some(at) = rows.placement(entity)? else {
            return Ok(None);
        };
        let Some(row) = rows.get(&aspect_key(at, entity, aspect))? else {
            return Ok(None);
        };
        let (at, shape) = (RowRef::new(entity, at.scope), self.shape(aspect)?);
        let values = disclosable(disclosure, rows.pages(), (at, &shape), row.cell())?;
        Ok(disclosure.project_observed(at, &shape, &values)?)
    }

    /// Hands `visit` each aspect row of `keys` whose projection differs
    /// from `rows.0` through `disclosures.0` to `rows.1` through
    /// `disclosures.1`, until it breaks. Each side is projected where the
    /// entity is placed on that side, so a row that moved partitions is
    /// told as its audience saw it before and sees it now, never one
    /// through the other's placement.
    pub(super) fn visit_diffs(
        &self,
        (disclose_old, disclose_new): (&Disclosure<'_>, &Disclosure<'_>),
        (old, new): (&RowSpace, &RowSpace),
        keys: BTreeSet<(EntityId, SchemaAspectId)>,
        visit: &mut dyn FnMut(RowDiff) -> Result<ControlFlow<()>, Error>,
    ) -> Result<ControlFlow<()>, Error> {
        for (entity, aspect) in keys {
            let before = self.observed_aspect(old, disclose_old, entity, aspect)?;
            let after = self.observed_aspect(new, disclose_new, entity, aspect)?;
            if observed_change(before.as_ref(), after.as_ref()) {
                let diff = RowDiff {
                    entity,
                    aspect,
                    before,
                    after,
                };
                if visit(diff)?.is_break() {
                    return Ok(ControlFlow::Break(()));
                }
            }
        }
        Ok(ControlFlow::Continue(()))
    }
}

/// A directory change re-decides every aspect, even if its physical
/// keys did not change. The two halves of a rekey name one logical row.
pub(super) fn changed_aspects(
    (old, new): (&RowSpace, &RowSpace),
    keys: impl IntoIterator<Item = RowKey>,
    include: impl Fn(&RowKey) -> bool,
) -> Result<BTreeSet<(EntityId, SchemaAspectId)>, Error> {
    let mut aspects = BTreeSet::new();
    let mut add = |key: &RowKey| {
        if include(key) {
            aspects.insert((key.entity(), key.aspect()));
        }
    };
    for key in keys {
        let entity = key.entity();
        if key.bundled() {
            add(&key);
        } else if key == directory_key(entity) {
            for rows in [old, new] {
                if let Some(at) = rows.placement(entity)? {
                    let range = RowKey::entity_range(Scope::Branch, at.cluster, entity);
                    rows.scan(&range, |key, _| add(key))?;
                }
            }
        }
    }
    Ok(aspects)
}
