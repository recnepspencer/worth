//! A scope move can change visibility without changing a single program
//! cell. Judge it once as a departure and arrival, with the reference of
//! the side the reader may see.

use std::collections::BTreeSet;

use worth_authz::{Disclosure, ReleaseFence, RowChange as Change, RowRef, RowShape};
use worth_id::{EntityId, ScopeKey};
use worth_value::Value;

use super::{scope_of, FieldRange, Home};
use crate::Error;
use worth_relational::{
    aspect_key, cell, directory_key, disclosable, DirectoryRow, RowChange, RowKey, RowSpace, Scope,
    PRESENCE, RESERVED_CLUSTERS,
};
use worth_relational::{CommitNode, Pages, StoredCell};

/// Births, deletions and changes of physical cluster alone already have
/// program row changes. A new scope must also reach the fence when the
/// presence and every aspect retain their keys and values.
pub(super) fn moved(change: &RowChange) -> bool {
    if change.key != directory_key(change.key.entity()) {
        return false;
    }
    let (Some(old), Some(new)) = (&change.before, &change.after) else {
        return false;
    };
    match (DirectoryRow::decode(old.cell()), DirectoryRow::decode(new)) {
        // A settled row never moves. It is told here when a witness did.
        (Ok(was), Ok(now)) => was.scope != now.scope || now.scope == ScopeKey::WITNESSED,
        _ => true, // Re-read at the fence to report an undecidable placement as lag.
    }
}

impl Home {
    /// Whether this audience may observe one of `changes` across the two
    /// heads.
    pub(super) fn observes(
        &self,
        range: Option<FieldRange>,
        (before, after): (&Disclosure<'_>, &Disclosure<'_>),
        (old, new): (&CommitNode, &CommitNode),
        changes: &[RowChange],
    ) -> Result<bool, Error> {
        // Broad cursors also serve producers. These inputs live outside
        // program clusters, including relations no policy happens to read.
        if range.is_none() {
            for change in changes {
                if change.key.cluster() == worth_relational::SystemCluster::RelationOut.id()
                    && super::posture::edge_visible(change, (old, new), (before, after))?
                {
                    return Ok(true);
                }
                if worth_relational::is_lineage_row(&change.key) {
                    for (rows, disclosure, cell) in [
                        (
                            &old.snapshot.rows,
                            before,
                            change.before.as_ref().map(|r| r.cell()),
                        ),
                        (&new.snapshot.rows, after, change.after.as_ref()),
                    ] {
                        if let Some(cell) = cell
                            && worth_relational::Record::decode(cell)?
                                .disclosed_at(rows, disclosure)?
                        {
                            return Ok(true);
                        }
                    }
                }
            }
        }
        let mut moves = BTreeSet::new();
        for change in changes.iter().filter(|change| moved(change)) {
            let entity = change.key.entity();
            if !moves.insert(entity) {
                continue;
            }
            if scope_of(&new.snapshot.rows, entity)? == Some(ScopeKey::WITNESSED) {
                let sides = (&old.snapshot.rows, &new.snapshot.rows);
                if self.regrounded_row(sides, entity, (before, after), range)? {
                    return Ok(true);
                }
                continue;
            }
            if let Some(range) = range
                && !self.pick_visible_at_heads(
                    (&old.snapshot.rows, &new.snapshot.rows),
                    (before, after),
                    entity,
                    range.key.0,
                )?
            {
                continue;
            }
            for (rows, leaving) in [(&old.snapshot.rows, true), (&new.snapshot.rows, false)] {
                if self.moved_row(rows, entity, (before, after), range, leaving)? {
                    return Ok(true);
                }
            }
        }
        for change in changes
            .iter()
            .filter(|change| change.key.cluster() < RESERVED_CLUSTERS)
        {
            let entity = change.key.entity();
            if moves.contains(&entity) || range.is_some_and(|r| r.key.0 != change.key.aspect()) {
                continue;
            }
            // An update left the scope unchanged. A deletion has only
            // the old placement, a birth only the new one.
            let head = if change.after.is_some() { new } else { old };
            let Some(scope) = scope_of(&head.snapshot.rows, entity)? else {
                continue;
            };
            // A row's presence is a row of no fields: the fence tells its
            // birth or removal wherever the row is visible, though every
            // field be absent or withheld (`LiveFootprint.lean`).
            let shape: RowShape = match change.key.aspect() == PRESENCE {
                true => RowShape::new([]),
                false => self.shared.schema.aspect(change.key.aspect())?.shape(),
            };
            if !self.pick_visible_at_heads(
                (&old.snapshot.rows, &new.snapshot.rows),
                (before, after),
                entity,
                change.key.aspect(),
            )? {
                continue;
            }
            let reference = RowRef::new(entity, scope);
            let cells = (
                change.before.as_ref().map(|row| row.cell()),
                change.after.as_ref(),
            );
            let pages = new.snapshot.rows.pages();
            if observed((before, after), (reference, &shape), cells, range, pages)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// An update cannot grant itself visibility by crossing a disclosure
    /// boundary. Birth and removal only have one placement to check.
    fn pick_visible_at_heads(
        &self,
        (old, new): (&RowSpace, &RowSpace),
        (before, after): (&Disclosure<'_>, &Disclosure<'_>),
        entity: EntityId,
        aspect: worth_id::SchemaAspectId,
    ) -> Result<bool, Error> {
        for (rows, access) in [(old, before), (new, after)] {
            if !self
                .shared
                .schema
                .pick_disclosed(rows, access, entity, aspect)?
                && rows.placement(entity)?.is_some()
            {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// A settled row stands where it stood, so only what its witnesses let
    /// this audience observe of it can differ, in presence or in a field.
    fn regrounded_row(
        &self,
        (old, new): (&RowSpace, &RowSpace),
        entity: EntityId,
        disclosures: (&Disclosure<'_>, &Disclosure<'_>),
        range: Option<FieldRange>,
    ) -> Result<bool, Error> {
        let reference = RowRef::new(entity, ScopeKey::WITNESSED);
        let watched = range.map(|range| range.key.0);
        let mut judged = BTreeSet::new();
        for rows in [old, new] {
            if let Some(at) = rows.placement(entity)? {
                let bundle = RowKey::entity_range(Scope::Branch, at.cluster, entity);
                rows.scan(&bundle, |key, _| {
                    judged.insert(*key);
                })?;
            }
        }
        for key in judged {
            let aspect = key.aspect();
            if watched.is_some_and(|watched| watched != aspect) {
                continue;
            }
            let shape = match aspect == PRESENCE {
                true => RowShape::new([]),
                false => self.shared.schema.aspect(aspect)?.shape(),
            };
            if !self.pick_visible_at_heads((old, new), disclosures, entity, aspect)? {
                continue;
            }
            let (was, now) = (old.get(&key)?, new.get(&key)?);
            let cells = (
                was.as_ref().map(|r| r.cell()),
                now.as_ref().map(|r| r.cell()),
            );
            if observed(disclosures, (reference, &shape), cells, range, new.pages())? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// A footprint observes presence, even for a fieldless entity. An
    /// aspect range instead observes just its disclosed key at this head.
    fn moved_row(
        &self,
        rows: &RowSpace,
        entity: EntityId,
        disclosures: (&Disclosure<'_>, &Disclosure<'_>),
        range: Option<FieldRange>,
        leaving: bool,
    ) -> Result<bool, Error> {
        let Some(at) = rows.placement(entity)? else {
            return Ok(false);
        };
        let reference = RowRef::new(entity, at.scope);
        let tell = |shape: &RowShape, values: &StoredCell| {
            let cells = if leaving {
                (Some(values), None)
            } else {
                (None, Some(values))
            };
            observed(disclosures, (reference, shape), cells, range, rows.pages())
        };
        if let Some(range) = range {
            let aspect = range.key.0;
            if aspect == PRESENCE {
                return Ok(false);
            }
            let Some(cell) = rows.get(&aspect_key(at, entity, aspect))? else {
                return Ok(false);
            };
            tell(&self.shared.schema.aspect(aspect)?.shape(), cell.cell())
        } else {
            tell(&RowShape::new([]), &cell(Vec::new()))
        }
    }
}

/// Judge only cells held at this reference. Across scopes each side is
/// a separate change, so neither can grant access to the other.
fn observed(
    (before, after): (&Disclosure<'_>, &Disclosure<'_>),
    (reference, shape): (RowRef, &RowShape),
    (old, new): (Option<&StoredCell>, Option<&StoredCell>),
    range: Option<FieldRange>,
    pages: &Pages,
) -> Result<bool, Error> {
    // Each side's verdict comes before its values: a spilled field its
    // audience may not observe stands empty, and its blob is never read.
    let load = |disclosure: &Disclosure<'_>, cell: Option<&StoredCell>| {
        cell.map(|cell| disclosable(disclosure, pages, (reference, shape), cell))
            .transpose()
    };
    let (old, new) = (load(before, old)?, load(after, new)?);
    let (old, new) = (old.as_deref(), new.as_deref());
    let change = match (old, new) {
        (None, Some(now)) => Change::inserted(reference, shape, now),
        (Some(was), Some(now)) => Change::updated(reference, shape, was, now),
        (Some(was), None) => Change::deleted(reference, shape, was),
        (None, None) => return Ok(false),
    };
    if !ReleaseFence::new(before, after).discloses(&change)? {
        return Ok(false);
    }
    if let Some(range) = range {
        let field = range.key.1;
        let matches = |disclosure: &Disclosure<'_>, cell: Option<&[Value]>| {
            let row = cell
                .map(|values| disclosure.project_observed(reference, shape, values))
                .transpose()?
                .flatten();
            Ok::<_, Error>(range.holds(field, row.as_ref()))
        };
        return Ok(matches(before, old)? || matches(after, new)?);
    }
    Ok(true)
}
