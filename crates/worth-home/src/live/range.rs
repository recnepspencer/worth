//! Dispatch on disclosed images at both heads. Any uncertainty is local
//! to the changed position unless the authority of the group changed.
use std::collections::BTreeMap;
use std::rc::Rc;
use worth_ptree::Crossing;
use worth_relational::{RowRegions, Schema, Selector, SelectorSource};

use worth_authz::{Audience, DisclosedRow, Disclosure, FieldAccess, RowRef};
use worth_id::{BranchId, EntityId, SchemaAspectId, TableId};
use worth_ptree::Interval;
use worth_value::{Timestamp, Value};

use super::registration::{Destination, Route, Routes, Tree};
use super::release::moved;
use super::{Home, Live, Touched};
use worth_relational::DbRoot;
use worth_relational::{aspect_key, DirectoryRow, RowChange, RowSpace, RESERVED_CLUSTERS};
use worth_relational::{posture_of, AuthorityPosture, Reader};

/// An `Int` field range a subscription narrows to.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct FieldRange {
    pub(super) key: (SchemaAspectId, usize),
    pub(super) bounds: Interval<i64>,
}

impl FieldRange {
    pub(super) fn routes(&self, schema: &Schema, reader: Reader) -> Option<Routes> {
        let (aspect, field) = self.key;
        let range = Value::Int(*self.bounds.lower())..=Value::Int(*self.bounds.upper());
        let selector = Selector::Keys {
            aspect,
            field: u16::try_from(field).ok()?,
            ranges: vec![worth_value::KeyRange::of(&range)?],
        };
        Route::new(
            schema,
            reader,
            schema.aspect(aspect).ok()?.table(),
            selector,
            None,
        )
        .map(Routes::from)
    }

    /// Whether the audience observes the watched field of `row`, and its
    /// value lies in the range. A withheld field never matches, so a range
    /// decides nothing from values the audience may not see.
    pub(super) fn holds(&self, field: usize, row: Option<&DisclosedRow>) -> bool {
        match row.and_then(|row| row.field(field)?.value()) {
            Some(Value::Int(value)) => self.bounds.lower() <= value && value <= self.bounds.upper(),
            _ => false,
        }
    }
}

fn members(tree: &Tree) -> impl Iterator<Item = Destination> + '_ {
    tree.tree().iter().map(|entry| {
        let Ok(((_, id), _)) = entry;
        id
    })
}

/// The ordered union of matching destinations. A membership expansion
/// references a single list of uncertain positions shared by the tree, one
/// from each table whose selector could not decide its rows.
#[derive(Default)]
pub(super) struct Matches {
    pub(super) widened: u64,
    pub(super) destinations: BTreeMap<Destination, Coverage>,
}

#[derive(Default)]
pub(super) struct Coverage {
    positions: Vec<usize>,
    shared: Vec<Rc<[usize]>>,
    full: bool,
    /// It watches a home record this delta wrote.
    pub(super) recorded: bool,
}

impl Coverage {
    pub(super) fn candidates<'a>(
        mut self,
        changes: &'a [RowChange],
        selected: &'a mut Vec<RowChange>,
    ) -> &'a [RowChange] {
        if self.full {
            return changes;
        }
        let positions = match self.shared.as_slice() {
            [only] if self.positions.is_empty() => only,
            lists => {
                for list in lists {
                    self.positions.extend_from_slice(list);
                }
                self.positions.sort_unstable();
                self.positions.dedup();
                &self.positions[..]
            }
        };
        selected.clear();
        selected.extend(positions.iter().filter_map(|&i| changes.get(i)).cloned());
        selected
    }
}

impl Matches {
    fn add(&mut self, tree: &Tree, change: Crossing<RowRegions>, positions: &[usize]) {
        let Ok(_) = tree.touched(&change, |id, _| {
            self.destinations
                .entry(*id)
                .or_default()
                .positions
                .extend_from_slice(positions);
        });
    }

    fn expand(&mut self, tree: &Tree, shared: &Rc<[usize]>) {
        for id in members(tree) {
            let coverage = self.destinations.entry(id).or_default();
            if coverage.shared.is_empty() {
                self.widened += 1;
            }
            coverage.shared.push(Rc::clone(shared));
        }
    }

    pub(super) fn recorded(&mut self, id: Destination) {
        self.destinations.entry(id).or_default().recorded = true;
    }

    fn full(&mut self, id: Destination) {
        self.destinations.entry(id).or_default().full = true;
    }
}

type ChangedRows = BTreeMap<EntityId, Vec<usize>>;

impl Live {
    /// Seed work only for the publishing branch and changed tables.
    pub(super) fn matched(
        &self,
        home: &Home,
        branch: BranchId,
        roots: (&DbRoot, &DbRoot),
        touched: &Touched<'_>,
        at: Option<Timestamp>,
    ) -> Matches {
        let changes = touched.rows.as_deref().unwrap_or_default();
        let mut hits = Matches::default();
        let Some(routes) = self.ranges.get(&branch) else {
            return hits;
        };
        for &id in &routes.unrouted {
            hits.full(id);
        }
        if routes.groups.is_empty()
            && routes.tables.is_empty()
            && routes.relations.is_empty()
            && routes.names.is_empty()
        {
            return hits;
        }
        let mut tables = BTreeMap::<TableId, ChangedRows>::new();
        for (pos, change) in changes.iter().enumerate() {
            if !routes.names.is_empty() && worth_relational::is_lineage_row(&change.key) {
                for key in worth_relational::WatchFootprint::name_targets(change) {
                    for &id in routes.names.get(&key).into_iter().flatten() {
                        hits.destinations.entry(id).or_default().positions.push(pos);
                    }
                }
                continue;
            }
            // Both halves change together. Judge the canonical outgoing
            // half once, even for a subscription following incoming edges.
            if change.key.cluster() == worth_relational::SystemCluster::RelationOut.id() {
                if let Some(destinations) = routes.relations.get(&change.key.aspect().get()) {
                    for &id in destinations {
                        hits.destinations.entry(id).or_default().positions.push(pos);
                    }
                }
                continue;
            }
            let entity = change.key.entity();
            let placement = moved(change);

            if (change.key.cluster() < RESERVED_CLUSTERS || placement)
                && (routes.groups.contains_key(&entity.table())
                    || routes.tables.contains_key(&entity.table()))
            {
                tables
                    .entry(entity.table())
                    .or_default()
                    .entry(entity)
                    .or_default()
                    .push(pos);
            }
        }
        for (table, rows) in tables {
            for &id in routes.tables.get(&table).into_iter().flatten() {
                let held = &mut hits.destinations.entry(id).or_default().positions;
                held.extend(rows.values().flatten());
            }
            if let Some(groups) = routes.groups.get(&table) {
                let held: Vec<_> = groups.iter().collect();
                for alike in held.chunk_by(|(a, _), (b, _)| (a.0, a.1) == (b.0, b.1)) {
                    let Some(&(&(reader, source, _), _)) = alike.first() else {
                        continue;
                    };
                    let postures = alike.iter().map(|&(&(_, _, held), tree)| (held, tree));
                    let postures: Vec<_> = postures.collect();
                    let audience = at.map(|at| reader.on(branch, at));
                    hits.route(home, roots, audience, (source, &postures), &rows, touched);
                }
            }
        }
        hits
    }
}

impl Matches {
    /// Stab before and after even on a rank-only update. A failed fact
    /// settlement overrides every provisional hit with full coverage.
    fn route(
        &mut self,
        home: &Home,
        roots: (&DbRoot, &DbRoot),
        audience: Option<Audience>,
        (source, postures): (SelectorSource, &[(AuthorityPosture, &Tree)]),
        rows: &ChangedRows,
        touched: &Touched<'_>,
    ) {
        let policy = home.shared.schema.policy();
        let mut uncertain = Vec::new();
        let stable = audience.and_then(|audience| {
            let branch = audience.branch();
            home.with_live_disclosures(audience, roots, None, |(old, new), (before, after)| {
                let posture = posture_of(roots.0, policy, audience, old)?;
                if roots.0.reference(branch)?.rewinds != roots.1.reference(branch)?.rewinds {
                    return Ok(None);
                }
                let published = posture_of(roots.1, policy, audience, new)?;
                if posture != published {
                    // A hidden edge beside an unrelated visible edit must not
                    // turn that edit into a wake. Hold the epoch fixed to rule
                    // out a simultaneous authority change, then apply the same
                    // affected-entity test as silent posture adoption.
                    if posture != posture_of(roots.1, policy, audience, old)? {
                        return Ok(None);
                    }
                    if home.sees_any(audience, roots, touched)? != super::Impact::Hidden {
                        return Ok(None);
                    }
                }
                let mut held = postures.iter();
                let Some(&(_, tree)) = held.find(|(posture, _)| *posture == published) else {
                    return Ok(None);
                };

                let left = Probe {
                    rows: &old.snapshot.rows,
                    disclosure: before,
                };
                let right = Probe {
                    rows: &new.snapshot.rows,
                    disclosure: after,
                };
                for (&entity, positions) in rows {
                    let values = probes((&left, &right), entity, source, &home.shared.schema);
                    match values {
                        Some(values) => self.add(tree, values, positions),
                        None => uncertain.extend_from_slice(positions),
                    }
                }
                Ok(Some(published))
            })
            .ok()
            .flatten()
        });
        for &(held, tree) in postures {
            if Some(held) != stable {
                for id in members(tree) {
                    let coverage = self.destinations.entry(id).or_default();
                    if !coverage.full {
                        self.widened += 1;
                        coverage.full = true;
                    }
                }
            } else if !uncertain.is_empty() {
                uncertain.sort_unstable();
                self.expand(tree, &Rc::from(std::mem::take(&mut uncertain)));
            }
        }
    }
}

struct Probe<'a> {
    rows: &'a RowSpace,
    disclosure: &'a Disclosure<'a>,
}

/// Hidden rows have no disclosed image. A missing source on a visible
/// row cannot rule out an edit to the rest of its watched fields.
fn probes(
    (old, new): (&Probe<'_>, &Probe<'_>),
    entity: EntityId,
    source: SelectorSource,
    schema: &Schema,
) -> Option<Crossing<RowRegions>> {
    let was = old.rows.placement(entity).ok()?;
    let now = new.rows.placement(entity).ok()?;
    if was.zip(now).is_some_and(|(a, b)| a != b) || (was.is_none() && now.is_none()) {
        return None;
    }
    let read = |side: &Probe<'_>, at: Option<DirectoryRow>| {
        let Some(at) = at else { return Some(None) };
        let row = RowRef::new(entity, at.scope);
        let mut hidden = false;
        let image = source.image(schema, entity, |aspect, field| {
            let shape = schema.aspect(aspect).ok()?.shape();
            let access = side.disclosure.row(row, &shape).ok()?;
            if !access.is_visible() {
                hidden = true;
                return None;
            }
            if access.field_access(field) != FieldAccess::Observed {
                return None;
            }
            let cell = side.rows.get(&aspect_key(at, entity, aspect)).ok()??;
            cell.cell()
                .materialize(side.rows.pages())
                .ok()?
                .get(field)
                .cloned()
        });
        if hidden {
            Some(None)
        } else {
            image.map(Some)
        }
    };
    Some(Crossing {
        before: read(old, was)?,
        after: read(new, now)?,
    })
}
