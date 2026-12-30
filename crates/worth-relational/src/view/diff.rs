//! What changed between two commits, only as far as the audience may see:
//! whole, bounded, or a page at a time.

use std::collections::BTreeSet;
use std::ops::ControlFlow;

use worth_authz::{DisclosedRow, Disclosure, RowRef};
use worth_id::{EntityId, SchemaAspectId};

use super::fields::disclosable;
use super::{ReadView, WatchFootprint};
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

/// One aspect row of [`RowDiff`] by name alone, with whether each commit
/// disclosed it while it was its branch's head.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AspectChange {
    pub entity: EntityId,
    pub aspect: SchemaAspectId,
    pub before: bool,
    pub after: bool,
}

/// For one entity and aspect, placement decides disclosure. Compare only
/// the resulting fields, keeping a visible presence (an empty slice)
/// distinct from a hidden or absent row.
pub(super) fn observed_change(before: Option<&DisclosedRow>, after: Option<&DisclosedRow>) -> bool {
    before.map(DisclosedRow::fields) != after.map(DisclosedRow::fields)
}

impl ReadView {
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
    /// hidden writes answer alike. At most one diff past `limit` is buffered.
    /// A supplied footprint restricts both disclosure and the limit to
    /// the watched aspects and their rows' presence changes.
    pub fn diff_from_within(
        &self,
        from: &ReadView,
        footprint: Option<&WatchFootprint>,
        limit: usize,
        visit: &mut dyn FnMut(RowDiff) -> Result<(), Error>,
    ) -> Result<bool, Error> {
        // Only a run past the limit fills a page one longer than it.
        let mut disclosed = Vec::new();
        self.diff_pages(from, footprint, limit.saturating_add(1), |page| {
            disclosed = page;
            Ok::<_, Error>(ControlFlow::Break(()))
        })?;
        if disclosed.len() > limit {
            return Ok(false);
        }
        disclosed.into_iter().try_for_each(visit)?;
        Ok(true)
    }

    /// Hands every row [`Self::diff_from`] answers to `visit`, in the same
    /// order, in pages of `page` rows (the last may be shorter), until it
    /// breaks. At most one page of rows is disclosed at a time, and no
    /// disclosure is open while `visit` runs. Hidden writes neither fill nor
    /// split a page (S8).
    pub fn diff_pages<E: From<Error>>(
        &self,
        from: &ReadView,
        footprint: Option<&WatchFootprint>,
        page: usize,
        visit: impl FnMut(Vec<RowDiff>) -> Result<ControlFlow<()>, E>,
    ) -> Result<(), E> {
        let keys = self.differing(from, |key| footprint.is_none_or(|watch| watch.covers(key)))?;
        self.paged((from, keys), page, Some, visit)
    }

    /// Compare just these logical rows through the same two historical
    /// disclosures as [`Self::changed_aspect_pages`]. Include [`crate::PRESENCE`]
    /// to observe birth and removal independently of field values.
    pub fn same_observations(
        &self,
        from: &Self,
        keys: &[(EntityId, SchemaAspectId)],
    ) -> Result<bool, Error> {
        let (then, now) = (from.as_then_read(), self.as_then_read());
        let (from, to) = (then.as_ref().unwrap_or(from), now.as_ref().unwrap_or(self));
        to.check_audience(from)?;
        from.disclose(|before| {
            to.disclose(|after| {
                let result = to.visit_diffs(
                    (before, after),
                    (from.rows(), to.rows()),
                    &mut keys.iter().copied(),
                    &mut |_| Ok(ControlFlow::Break(())),
                )?;
                Ok(result.is_continue())
            })
        })
    }

    /// Names the rows that differ between the two commits, as each was
    /// disclosed [while it was the head](Self::as_then_read), paged as
    /// [`Self::diff_pages`] pages. No later head decides the answer, so it
    /// may be kept for the pair of commits.
    pub fn changed_aspect_pages<E: From<Error>>(
        &self,
        from: &ReadView,
        footprint: Option<&WatchFootprint>,
        page: usize,
        visit: impl FnMut(Vec<AspectChange>) -> Result<ControlFlow<()>, E>,
    ) -> Result<(), E> {
        let named = |diff: RowDiff| {
            Some(AspectChange {
                entity: diff.entity,
                aspect: diff.aspect,
                before: diff.before.is_some(),
                after: diff.after.is_some(),
            })
        };
        self.paged_as_then_read(from, footprint, page, named, visit)
    }

    /// The entities with a row [`Self::diff_from`] answers that
    /// `footprint` covers, ascending, unless more than `limit` of them
    /// differ: then `None`. Rows it does not cover are neither disclosed
    /// nor counted, so neither another table's rows nor an unwatched field
    /// costs anything, and an entity counts once however many of its
    /// aspects differ. Only disclosed diffs count, so how much was written
    /// to rows the audience may not see never decides whether the bound is
    /// crossed (S8). A settled row that stood at `from`'s commit is told
    /// when a witness has left since, though `from` no longer shows it.
    /// Refused as [`Self::diff_from`] is.
    pub fn changed_rows_within(
        &self,
        from: &ReadView,
        footprint: &WatchFootprint,
        limit: usize,
    ) -> Result<Option<Vec<EntityId>>, Error> {
        let mut entities = Vec::new();
        self.changed_row_pages(from, footprint, limit.saturating_add(1), |page| {
            entities = page;
            Ok::<_, Error>(ControlFlow::Break(()))
        })?;
        Ok((entities.len() <= limit).then_some(entities))
    }

    /// Hands every entity [`Self::changed_rows_within`] counts to `visit`,
    /// ascending and once each, paged as [`Self::diff_pages`] pages.
    pub fn changed_row_pages<E: From<Error>>(
        &self,
        from: &ReadView,
        footprint: &WatchFootprint,
        page: usize,
        visit: impl FnMut(Vec<EntityId>) -> Result<ControlFlow<()>, E>,
    ) -> Result<(), E> {
        let mut last = None;
        let distinct =
            |diff: RowDiff| (last.replace(diff.entity) != Some(diff.entity)).then_some(diff.entity);
        self.paged_as_then_read(from, Some(footprint), page, distinct, visit)
    }

    /// `select` may keep names only: neither view's head fences the values.
    fn paged_as_then_read<T, E: From<Error>>(
        &self,
        from: &ReadView,
        footprint: Option<&WatchFootprint>,
        page: usize,
        select: impl FnMut(RowDiff) -> Option<T>,
        visit: impl FnMut(Vec<T>) -> Result<ControlFlow<()>, E>,
    ) -> Result<(), E> {
        let (then, now) = (from.as_then_read(), self.as_then_read());
        let (from, to) = (then.as_ref().unwrap_or(from), now.as_ref().unwrap_or(self));
        let keys = match footprint {
            Some(watch) => watch.differing(from, to)?,
            None => to.differing(from, |_| true)?,
        };
        to.paged((from, keys), page, select, visit)
    }

    /// Discloses `keys` from the view `from` to this one a page at a time.
    /// Each page opens both disclosures and lets go of them before `visit`.
    fn paged<T, E: From<Error>>(
        &self,
        (from, keys): (&ReadView, BTreeSet<(EntityId, SchemaAspectId)>),
        page: usize,
        mut select: impl FnMut(RowDiff) -> Option<T>,
        mut visit: impl FnMut(Vec<T>) -> Result<ControlFlow<()>, E>,
    ) -> Result<(), E> {
        let sides = (from.rows(), self.rows());
        let mut keys = keys.into_iter();
        loop {
            let mut held = Vec::new();
            let more = from.disclose(|before| {
                self.disclose(|after| {
                    self.visit_diffs((before, after), sides, &mut keys, &mut |diff| {
                        held.extend(select(diff));
                        Ok(match held.len() >= page {
                            true => ControlFlow::Break(()),
                            false => ControlFlow::Continue(()),
                        })
                    })
                })
            })?;
            if (!held.is_empty() && visit(held)?.is_break()) || more.is_continue() {
                return Ok(());
            }
        }
    }

    /// The program rows that may differ from the view `from` to this one:
    /// every one written between them, and every aspect of an entity that
    /// moved, whose move re-decides them all, written or not. Refused
    /// unless `from` is of this home and of this view's principal and
    /// purpose.
    pub(super) fn differing(
        &self,
        from: &ReadView,
        include: impl Fn(&RowKey) -> bool,
    ) -> Result<BTreeSet<(EntityId, SchemaAspectId)>, Error> {
        let (old, new) = (from.rows(), self.rows());
        let same_filter = self.same_filter(from)?;
        if same_filter || super::diff_scope::incremental_eligible(self, from)? {
            let (rows, entered) = old.diff(new)?;
            self.note_entered(entered);
            if let Some(affected) = super::witnessed::affected_rows(self, from, &rows, same_filter)?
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
        self.check_audience(from)?;
        // Two heads can place a witness apart under one basis.
        if self.schema.has_witnessed_rows() && !self.fenced_alike(from) {
            return Ok(false);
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

    pub(super) fn check_audience(&self, from: &Self) -> Result<(), Error> {
        let (ours, theirs) = (self.audience, from.audience);
        if self.root.home != from.root.home
            || ours.principal() != theirs.principal()
            || ours.purpose() != theirs.purpose()
        {
            return Err(Error::ForeignView);
        }
        Ok(())
    }

    /// Whether no third commit decides what differs between the views: each
    /// is at its own head, or one head fences both.
    pub(super) fn fenced_alike(&self, from: &Self) -> bool {
        (self.at_head() && from.at_head()) || (self.is_head(&from.head) && from.is_head(&self.head))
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
        if self.schema.measured(aspect)
            || !self
                .schema()
                .pick_disclosed(rows, disclosure, entity, aspect)?
        {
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
        keys: &mut dyn Iterator<Item = (EntityId, SchemaAspectId)>,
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
