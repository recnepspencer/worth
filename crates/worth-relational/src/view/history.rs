//! History through a view: which commits changed a row, and what changed
//! between two commits — both only as far as the audience may see.

use std::collections::BTreeSet;
use std::ops::ControlFlow;

use worth_authz::{DisclosedRow, Disclosure, RowRef};
use worth_id::{CommitId, EntityId, SchemaAspectId};

use super::lookup::DisclosedLookup;
use super::{ReadView, WatchFootprint};
use crate::rows::{directory_key, DirectoryRow, RowKey, RowSpace, Scope, RESERVED_CLUSTERS};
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

impl ReadView {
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
        let key = at.key(aspect);
        let (shape, reference) = (self.shape(aspect)?, at.row());
        let mut found = Vec::new();
        self.disclose(|disclosure| {
            let projected = |rows: &RowSpace| -> Result<Option<DisclosedRow>, Error> {
                Ok(rows
                    .get(&key)?
                    .map(|row| disclosure.project_observed(reference, &shape, row.cell()))
                    .transpose()?
                    .flatten())
            };
            let mut node = Some(self.selected.clone());
            while let Some(commit) = node.filter(|_| found.len() < limit) {
                let parent = commit
                    .parents
                    .first()
                    .map(|parent| self.root.commit(*parent))
                    .transpose()?;
                let wrote = commit
                    .writes
                    .load()?
                    .binary_search_by(|write| write.key.cmp(&key))
                    .is_ok();
                if wrote {
                    let before = match &parent {
                        Some(parent) => projected(&parent.snapshot.rows)?,
                        None => None,
                    };
                    if projected(&commit.snapshot.rows)? != before {
                        found.push(commit.id);
                    }
                }
                node = parent;
            }
            Ok(())
        })?;
        Ok(found)
    }

    /// The aspect rows whose disclosed projection differs from the view
    /// `from` to this one; a change to withheld fields only is not one.
    /// `from` may read any commit of any branch of this home, so an undo,
    /// a redo and a switch of branch each answer what differs between the
    /// two commits, at a cost in the rows that differ. Each side is
    /// disclosed as its own view discloses it, so nothing `from`'s
    /// audience could not see there is told through this view's rights.
    /// Refused unless `from` is of this home and of this view's principal
    /// and purpose.
    pub fn diff_from(&self, from: &ReadView) -> Result<Vec<RowDiff>, Error> {
        let mut diffs = Vec::new();
        self.diff_from_within(from, usize::MAX, &mut |diff| {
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
    pub fn diff_from_within(
        &self,
        from: &ReadView,
        limit: usize,
        visit: &mut dyn FnMut(RowDiff) -> Result<(), Error>,
    ) -> Result<bool, Error> {
        let keys = self.differing(from)?;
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
        let mut keys = self.differing(from)?;
        keys.retain(|key| footprint.covers(key));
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
    fn differing(&self, from: &ReadView) -> Result<BTreeSet<RowKey>, Error> {
        let (ours, theirs) = (self.audience, from.audience);
        if self.root.home != from.root.home
            || ours.principal() != theirs.principal()
            || ours.purpose() != theirs.purpose()
        {
            return Err(Error::ForeignView);
        }
        let (old, new) = (from.rows(), self.rows());
        let (rows, entered) = old.diff(new)?;
        self.note_entered(entered);
        let mut keys = BTreeSet::new();
        for row in rows {
            let key = row.key;
            if key == directory_key(key.entity()) {
                for rows in [old, new] {
                    aspects_of(rows, key.entity(), &mut keys)?;
                }
            } else if key.cluster() < RESERVED_CLUSTERS {
                keys.insert(key);
            }
        }
        Ok(keys)
    }

    /// Hands `visit` each aspect row of `keys` whose projection differs
    /// from `rows.0` through `disclosures.0` to `rows.1` through
    /// `disclosures.1`, until it breaks. Each side is projected where the
    /// entity is placed on that side, so a row that moved partitions is
    /// told as its audience saw it before and sees it now, never one
    /// through the other's placement.
    fn visit_diffs(
        &self,
        (disclose_old, disclose_new): (&Disclosure<'_>, &Disclosure<'_>),
        (old, new): (&RowSpace, &RowSpace),
        keys: BTreeSet<RowKey>,
        visit: &mut dyn FnMut(RowDiff) -> Result<ControlFlow<()>, Error>,
    ) -> Result<ControlFlow<()>, Error> {
        for key in keys {
            let entity = key.entity();
            let (before, after) = (old.get(&key)?, new.get(&key)?);
            let (was, is) = (placement(old, entity)?, placement(new, entity)?);
            let cells = (
                before.as_ref().map(|row| &**row.cell()),
                after.as_ref().map(|row| &**row.cell()),
            );
            if cells.0 == cells.1 && was.map(|at| at.scope) == is.map(|at| at.scope) {
                continue;
            }
            let shape = self.shape(key.aspect())?;
            let shown =
                |disclosure: &Disclosure<'_>, at: Option<DirectoryRow>, cell| match (at, cell) {
                    (Some(at), Some(cell)) => {
                        disclosure.project_observed(RowRef::new(entity, at.scope), &shape, cell)
                    }
                    _ => Ok(None),
                };
            let before = shown(disclose_old, was, cells.0)?;
            let after = shown(disclose_new, is, cells.1)?;
            if before != after {
                let diff = RowDiff {
                    entity,
                    aspect: key.aspect(),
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

/// Where `entity` is placed in `rows`, if it lives there.
fn placement(rows: &RowSpace, entity: EntityId) -> Result<Option<DirectoryRow>, Error> {
    (rows.get(&directory_key(entity))?)
        .map(|row| DirectoryRow::decode(row.cell()))
        .transpose()
}

/// Adds to `keys` every aspect row `entity` holds in `rows`.
fn aspects_of(rows: &RowSpace, entity: EntityId, keys: &mut BTreeSet<RowKey>) -> Result<(), Error> {
    let Some(at) = placement(rows, entity)? else {
        return Ok(());
    };
    let range = RowKey::entity_range(Scope::Branch, at.cluster, entity);
    rows.scan(&range, |key, _| {
        keys.insert(*key);
    })
}
