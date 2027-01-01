//! A footprint: the tables whose rows a consumer reads and the aspects of
//! them it reads. A live subscription narrowed to one is told only of
//! changes to them, and a view diff bounded by one reads and counts nothing
//! else.

use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroUsize;

use worth_id::{EntityId, SchemaAspectId, TableId};

use super::ReadView;
use crate::rows::{directory_range, RowKey, SystemCluster, PRESENCE, RESERVED_CLUSTERS};
use crate::{Error, FieldSelection};

/// The tables whose rows a consumer reads, and the aspects of them it
/// reads; changes to any other aspect of a program row never concern it.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct WatchFootprint {
    /// Tables whose rows' birth and removal concern it, whatever fields
    /// (none, for a row of no fields) it reads of them.
    tables: Box<[TableId]>,
    aspects: Box<[(TableId, SchemaAspectId)]>,
    /// Of a table named here, only changes to rows the selector meets.
    selectors: Box<[(TableId, super::Selector)]>,
    home_records: Box<[RowKey]>,
    /// Recorded point and adjacency reads, absent on ordinary page watches.
    points: Option<Box<Points>>,
    broad: bool,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
struct Points {
    rows: BTreeMap<EntityId, FieldSelection>,
    witnesses: BTreeSet<(EntityId, TableId)>,
    groups: BTreeSet<(TableId, SchemaAspectId, EntityId, Vec<u8>)>,
    relations: BTreeSet<(u32, Option<(EntityId, bool)>)>,
    /// Directory moves only. No field or birth dependency on unrelated rows.
    placements: BTreeSet<TableId>,
    postings: BTreeSet<(SchemaAspectId, EntityId)>,
    names: BTreeSet<RowKey>,
}

/// Adds `item` to an ascending set. A parked query holds its footprint for
/// as long as it lives, so the set keeps no spare room.
fn include<T: Ord>(set: &mut Box<[T]>, item: T) {
    if let Err(at) = set.binary_search(&item) {
        let mut held = std::mem::take(set).into_vec();
        held.insert(at, item);
        *set = held.into_boxed_slice();
    }
}

impl WatchFootprint {
    /// Watches nothing yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// Also watches the rows of `table` themselves: their birth and
    /// removal, though it read none of their fields.
    pub fn table(mut self, table: TableId) -> Self {
        include(&mut self.tables, table);
        self
    }

    /// Also watches `aspect` of the rows of `table`, and those rows.
    pub fn with(mut self, table: TableId, aspect: SchemaAspectId) -> Self {
        include(&mut self.aspects, (table, aspect));
        self.table(table)
    }

    /// Narrows which rows of `table` schedule the consumer; its other
    /// tables still schedule it on any row. The release fence and view diff
    /// judge all watched fields either way.
    pub fn select(mut self, table: TableId, mut selector: super::Selector) -> Self {
        if let super::Selector::Keys { ranges, .. } = &mut selector {
            ranges.shrink_to_fit();
        }
        let mut held = self.selectors.into_vec();
        held.retain(|(other, _)| *other != table);
        held.push((table, selector));
        held.sort_unstable_by_key(|(other, _)| *other);
        self.selectors = held.into_boxed_slice();
        self
    }

    /// Also watches writes of the keyed home record stored at `record`
    /// ([`crate::keyed_record_key`]), which no branch row change carries.
    pub fn home_record(mut self, record: RowKey) -> Self {
        include(&mut self.home_records, record);
        self
    }

    pub(crate) fn aspects(&self) -> impl Iterator<Item = (TableId, SchemaAspectId)> + '_ {
        self.aspects.iter().copied()
    }

    pub fn tables(&self) -> impl Iterator<Item = TableId> + '_ {
        self.tables.iter().copied()
    }

    pub fn selector(&self, table: TableId) -> Option<&super::Selector> {
        let held = self.selectors.iter().find(|(held, _)| *held == table);
        held.map(|(_, selector)| selector)
    }

    pub fn home_records(&self) -> impl Iterator<Item = RowKey> + '_ {
        self.home_records.iter().copied()
    }

    pub fn watches_table(&self, table: TableId) -> bool {
        self.tables.binary_search(&table).is_ok()
    }

    /// Whether this footprint watches the given field of the table.
    pub fn watches(&self, table: TableId, aspect: SchemaAspectId) -> bool {
        self.aspects.binary_search(&(table, aspect)).is_ok()
    }

    /// Fall back to the disclosed stream for observations without a row route.
    pub fn broad() -> Self {
        Self {
            broad: true,
            ..Self::default()
        }
    }

    pub fn has_groups(&self) -> bool {
        self.points.as_ref().is_some_and(|p| !p.groups.is_empty())
    }
    pub fn is_broad(&self) -> bool {
        self.broad
    }

    /// Exact record, including negative reads and the implicit display deadline.
    pub fn row(mut self, view: &ReadView, row: EntityId, mut fields: FieldSelection) -> Self {
        if let FieldSelection::Fields(selected) = &mut fields {
            selected.extend(view.schema().deadlines().get(&row.table()));
        }
        self.points
            .get_or_insert_with(Box::default)
            .rows
            .entry(row)
            .or_insert_with(|| FieldSelection::Fields(BTreeSet::new()))
            .union(fields);
        self
    }

    /// None observes the whole relation. A point names the owner and whether
    /// the read followed incoming rather than outgoing edges.
    /// An unchanged link can cross the disclosure boundary when either end
    /// or its identifying row moves. Hidden neighbours have no recorded id.
    pub fn relation(
        mut self,
        view: &ReadView,
        kind: u32,
        owner: Option<(EntityId, bool)>,
    ) -> Result<Self, Error> {
        let schema = view.schema();
        let relation = schema.relation(kind)?;
        let points = self.points.get_or_insert_with(Box::default);
        points.relations.insert((kind, owner));
        points.placements.extend([relation.from(), relation.to()]);
        if let Some(aspect) = relation.identified() {
            points.placements.insert(schema.aspect(aspect)?.table());
        }
        Ok(self)
    }

    /// A spatial selector may not suppress independent point or join
    /// obligations on the same table.
    pub fn selects_only(&self, table: TableId) -> bool {
        self.points.as_ref().is_none_or(|p| {
            !p.placements.contains(&table) && !p.rows.keys().any(|row| row.table() == table)
        })
    }

    pub(crate) fn posting(&mut self, table: TableId, aspect: SchemaAspectId, end: EntityId) {
        let points = self.points.get_or_insert_with(Box::default);
        points.placements.insert(table);
        points.postings.insert((aspect, end));
    }

    /// A newly materialized pair has no row route yet. Its side posting
    /// can enter or leave the requested partition on either head.
    pub fn covers_posting(&self, change: &crate::RowChange) -> bool {
        let Some(points) = &self.points else {
            return false;
        };
        if points.postings.is_empty() || change.key.cluster() >= RESERVED_CLUSTERS {
            return false;
        }
        change
            .before
            .iter()
            .map(|r| r.cell())
            .chain(change.after.iter())
            .any(|cell| {
                matches!(cell.field(0), Some(worth_value::Value::Entity(id))
                if points.postings.contains(&(change.key.aspect(), *id)))
            })
    }

    pub(crate) fn name_route(&mut self, key: RowKey) {
        self.points
            .get_or_insert_with(Box::default)
            .names
            .insert(key);
    }

    pub fn name_routes(&self) -> impl Iterator<Item = RowKey> + '_ {
        self.points.iter().flat_map(|p| p.names.iter().copied())
    }

    /// A holder lookup observes both the departing and arriving holder.
    pub fn name_targets(change: &crate::RowChange) -> impl Iterator<Item = RowKey> + '_ {
        std::iter::once(change.key).chain(
            change
                .before
                .iter()
                .map(|r| r.cell())
                .chain(change.after.iter())
                .filter_map(|cell| crate::naming::Record::decode(cell).ok())
                .filter_map(|record| crate::naming::holder_key(record.state.holder())),
        )
    }

    pub fn relations(&self) -> impl Iterator<Item = u32> + '_ {
        self.points
            .iter()
            .flat_map(|p| p.relations.iter().map(|&(kind, _)| kind))
    }

    pub fn routed_tables(&self) -> impl Iterator<Item = TableId> + '_ {
        self.tables().chain(self.points.iter().flat_map(|p| {
            p.rows
                .keys()
                .map(|r| r.table())
                .chain(p.placements.iter().copied())
                .chain(p.groups.iter().map(|g| g.0))
                .chain(p.witnesses.iter().map(|w| w.1))
        }))
    }

    pub fn watches_placement(&self, row: EntityId) -> bool {
        self.watches_table(row.table())
            || self
                .points
                .as_ref()
                .is_some_and(|p| p.rows.contains_key(&row) || p.placements.contains(&row.table()))
    }

    pub fn group(
        mut self,
        table: TableId,
        aspect: SchemaAspectId,
        owner: EntityId,
        key: &[u8],
    ) -> Self {
        self.points.get_or_insert_with(Box::default).groups.insert((
            table,
            aspect,
            owner,
            key.to_vec(),
        ));
        self
    }

    /// Watch the disclosed postings for a single subject and answer table.
    pub fn witness(mut self, subject: EntityId, table: TableId) -> Self {
        self.points
            .get_or_insert_with(Box::default)
            .witnesses
            .insert((subject, table));
        self
    }

    /// Compare disclosed postings and both images of any crossed reduction.
    pub fn recorded_changed(
        &self,
        schema: &crate::Schema,
        roots: (
            &std::sync::Arc<crate::DbRoot>,
            &std::sync::Arc<crate::DbRoot>,
        ),
        audience: worth_authz::Audience,
        changes: &[crate::RowChange],
    ) -> Result<bool, Error> {
        let Some(points) = &self.points else {
            return Ok(false);
        };
        if points.groups.is_empty() && points.witnesses.is_empty() {
            return Ok(false);
        }
        let tables: BTreeSet<_> = changes
            .iter()
            .map(|change| change.key.entity().table())
            .collect();
        let aspects: BTreeSet<_> = points
            .groups
            .iter()
            .filter(|group| tables.contains(&group.0))
            .map(|group| group.1)
            .collect();
        if aspects.is_empty() && !points.witnesses.iter().any(|w| tables.contains(&w.1)) {
            return Ok(false);
        }
        let before = ReadView::at(schema.clone(), roots.0.clone(), audience, None)?;
        let after = ReadView::at(schema.clone(), roots.1.clone(), audience, None)?;
        for &(subject, table) in &points.witnesses {
            if tables.contains(&table) && !after.same_answers(&before, subject, table)? {
                return Ok(true);
            }
        }
        if aspects.is_empty() {
            return Ok(false);
        }
        let images = crate::indexes::reading_crossings(
            schema,
            (before.rows(), after.rows()),
            changes,
            aspects.into_iter(),
        )?;
        for (_, aspect, owner, key) in &points.groups {
            let region = crate::regions::RowRegion::whole(
                crate::regions::Lane::Global(*aspect),
                crate::regions::Extent::Reduction(*owner, key.clone()),
            );
            if !images.iter().any(|image| image.crosses(&region)) {
                continue;
            }
            if !after.same_group_sample(&before, *aspect, *owner, key)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// During revalidation retain every route of the last delivered answer.
    /// Different selectors conservatively widen to their underlying table.
    pub fn union(&self, next: &Self) -> Self {
        let mut both = self.clone();
        both.broad |= next.broad;
        for table in next.tables() {
            both = both.table(table);
        }
        for (table, aspect) in next.aspects() {
            both = both.with(table, aspect);
        }
        for record in next.home_records() {
            both = both.home_record(record);
        }
        both.selectors = self
            .selectors
            .iter()
            .filter(|(table, selector)| next.selector(*table) == Some(selector))
            .cloned()
            .collect();
        if let Some(points) = &next.points {
            let held = both.points.get_or_insert_with(Box::default);
            held.groups.extend(points.groups.iter().cloned());
            held.relations.extend(&points.relations);
            held.placements.extend(&points.placements);
            held.postings.extend(&points.postings);
            held.names.extend(&points.names);
            held.witnesses.extend(&points.witnesses);
            for (&row, fields) in &points.rows {
                held.rows
                    .entry(row)
                    .or_insert_with(|| FieldSelection::Fields(BTreeSet::new()))
                    .union(fields.clone());
            }
        }
        both
    }

    /// Match program-row presence and fields or the endpoints of a changed
    /// relation. Disclosure is checked separately before any wake.
    pub fn covers(&self, key: &RowKey) -> bool {
        if self.broad {
            return key.cluster() < RESERVED_CLUSTERS || crate::rows::Edge::from_row(key).is_some();
        }
        let (table, aspect) = (key.entity().table(), key.aspect());
        if let Some(points) = &self.points {
            if let Some(edge) = crate::rows::Edge::from_row(key) {
                let has = |point| points.relations.contains(&(edge.kind, point));
                return has(None) || has(Some((edge.from, false))) || has(Some((edge.to, true)));
            }
            if key.cluster() < RESERVED_CLUSTERS
                && let Some(fields) = points.rows.get(&key.entity())
                && match fields {
                    FieldSelection::Whole => true,
                    FieldSelection::Fields(fields) => {
                        aspect == PRESENCE || fields.contains(&aspect)
                    }
                }
            {
                return true;
            }
        }
        key.cluster() < RESERVED_CLUSTERS
            && match aspect == PRESENCE {
                true => self.watches_table(table),
                false => self.watches(table, aspect),
            }
    }
}

impl WatchFootprint {
    /// Within a cluster, entity keys sort by table. A subtree spanning
    /// clusters may contain any table. Directory changes also matter when
    /// two disclosure scopes map to the same physical cluster.
    fn intersects(&self, low: &RowKey, high: Option<&RowKey>) -> bool {
        let directory = SystemCluster::Directory.id();
        if low.cluster() > directory {
            return false;
        }
        let Some(high) = high else { return true };
        if low.cluster() != high.cluster() {
            return true;
        }
        let first = self
            .tables
            .partition_point(|&table| table < low.entity().table());
        (low.bundled() || low.cluster() == directory)
            && self
                .tables
                .get(first)
                .is_some_and(|&table| table <= high.entity().table())
    }

    pub(super) fn differing(
        &self,
        from: &ReadView,
        to: &ReadView,
    ) -> Result<BTreeSet<(EntityId, SchemaAspectId)>, Error> {
        let (old, new) = (from.rows(), to.rows());
        let mut entities = BTreeSet::new();
        let same = to.same_filter(from)?;
        // Only a watched witness-dependent row can change visibility when
        // an unrelated table's placements move under an unchanged filter.
        let witnessed = self.tables().any(|table| to.schema.witnessed(table));
        if same && !witnessed {
            let entered = old.tree().diff_intersecting(
                new.tree(),
                |a, b| self.intersects(a, b),
                |key, _, _| {
                    entities.insert(key.entity());
                    Ok(())
                },
            )?;
            to.note_entered(entered);
        } else if same || super::diff_scope::incremental_eligible(to, from)? {
            // Follow moves through the reverse witness records and policy
            // paths before narrowing the resulting logical aspect keys.
            return to.differing(from, |key| self.covers(key));
        } else {
            // A different authority can re-decide every watched row.
            for table in self.tables() {
                for rows in [old, new] {
                    rows.scan(&directory_range(table), |key, _| {
                        entities.insert(key.entity());
                    })?;
                }
            }
        }
        let mut keys = BTreeSet::new();
        super::diff_scope::entity_aspects(
            (old, new),
            &entities,
            |key| self.covers(key),
            &mut keys,
        )?;
        Ok(keys)
    }
}

impl ReadView {
    /// Compare a table projection and individual rows in one bounded diff.
    pub fn same_projection(
        &self,
        old: &ReadView,
        rows: &BTreeMap<EntityId, BTreeSet<SchemaAspectId>>,
        tables: &BTreeMap<TableId, BTreeSet<SchemaAspectId>>,
        page: NonZeroUsize,
    ) -> Result<bool, Error> {
        use std::ops::ControlFlow;
        let mut watch = WatchFootprint::new();
        for (table, selected) in tables
            .iter()
            .map(|(&t, s)| (t, s))
            .chain(rows.iter().map(|(r, s)| (r.table(), s)))
        {
            for &aspect in selected {
                watch = watch.with(table, aspect);
            }
        }
        let mut same = true;
        self.changed_aspect_pages(old, Some(&watch), page.get(), |page| {
            for row in page {
                if rows
                    .get(&row.entity)
                    .into_iter()
                    .chain(tables.get(&row.entity.table()))
                    .any(|fields| fields.contains(&row.aspect))
                {
                    same = false;
                    return Ok::<_, Error>(ControlFlow::Break(()));
                }
            }
            Ok(ControlFlow::Continue(()))
        })?;
        Ok(same)
    }
}
