//! Range subscriptions: a subscription narrowed to rows whose disclosed
//! `Int` field lies in a range, matched against each commit's changes by
//! stabbing the inverse predicate tree of every watched field.

use std::collections::BTreeMap;
use std::rc::Rc;

use worth_authz::{Audience, DisclosedRow, Disclosure, FieldAccess, RowRef, RowShape};
use worth_id::{BranchId, EntityId, SchemaAspectId, TableId};
use worth_ptree::Interval;
use worth_value::{Timestamp, Value};

use super::registration::{Destination, Postures, Tree};
use super::release::moved;
use super::{Home, Live, Touched};
use worth_relational::DbRoot;
use worth_relational::{
    aspect_key, DirectoryRow, RowChange, RowSpace, StoredCell, RESERVED_CLUSTERS,
};
use worth_relational::{posture_of, Reader};

/// Aspect ranges examine the changed cell. Row predicates examine both
/// heads of the entity even if only a different aspect changed.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(super) enum RangeKey {
    Aspect(SchemaAspectId, usize),
    Row(TableId, Reader, SchemaAspectId),
}

/// An `Int` field range a subscription narrows to.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct FieldRange {
    pub(super) key: RangeKey,
    pub(super) bounds: Interval<i64>,
}

impl FieldRange {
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

fn int_at(fields: Option<&StoredCell>, field: usize) -> Option<i64> {
    let Value::Int(value) = fields?.field(field)? else {
        return None;
    };
    Some(*value)
}

/// The ordered union of matching destinations. A membership expansion
/// references a single list of uncertain positions shared by the tree.
#[derive(Default)]
pub(super) struct Matches {
    pub(super) widened: u64,
    pub(super) destinations: BTreeMap<Destination, Coverage>,
}

#[derive(Default)]
pub(super) struct Coverage {
    positions: Vec<usize>,
    shared: Option<Rc<[usize]>>,
    full: bool,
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
        let shared = self.shared.as_deref().unwrap_or_default();
        let positions = if self.positions.is_empty() {
            shared
        } else {
            self.positions.extend_from_slice(shared);
            self.positions.sort_unstable();
            self.positions.dedup();
            &self.positions
        };
        selected.clear();
        selected.extend(positions.iter().filter_map(|&i| changes.get(i)).cloned());
        selected
    }
}

impl Matches {
    fn add(&mut self, tree: &Tree, values: [Option<i64>; 2], positions: &[usize]) {
        for value in values.into_iter().flatten() {
            tree.stab(value, |id| {
                self.destinations
                    .entry(id)
                    .or_default()
                    .positions
                    .extend_from_slice(positions);
            });
        }
    }

    fn expand(&mut self, tree: &Tree, shared: &Rc<[usize]>) {
        for id in tree.members() {
            self.widened += 1;
            self.destinations.entry(id).or_default().shared = Some(Rc::clone(shared));
        }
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
        changes: &[RowChange],
        at: Option<Timestamp>,
    ) -> Matches {
        let mut hits = Matches::default();
        let Some(routes) = self.ranges.get(&branch) else {
            return hits;
        };
        for &id in &routes.ordinary {
            hits.full(id);
        }
        if routes.rows.is_empty() && routes.aspects.is_empty() {
            return hits;
        }
        let mut tables = BTreeMap::<TableId, ChangedRows>::new();
        let mut moves = Vec::new();
        for (pos, change) in changes.iter().enumerate() {
            let aspect = change.key.aspect();
            for (&(_, field), tree) in routes.aspects.range((aspect, 0)..=(aspect, usize::MAX)) {
                hits.add(
                    tree,
                    [
                        int_at(change.before.as_ref().map(|r| r.cell()), field),
                        int_at(change.after.as_ref(), field),
                    ],
                    &[pos],
                );
            }
            let entity = change.key.entity();
            let placement = moved(change);
            if placement {
                moves.push(pos);
            }
            if (change.key.cluster() < RESERVED_CLUSTERS || placement)
                && routes.rows.contains_key(&entity.table())
            {
                tables
                    .entry(entity.table())
                    .or_default()
                    .entry(entity)
                    .or_default()
                    .push(pos);
            }
        }
        // An explicit range without a footprint reaches disclosure even
        // on an empty slice: a clock or authority failure must still lag it.
        if !routes.aspects.is_empty() {
            let shared = Rc::from(moves);
            for tree in routes.aspects.values() {
                hits.expand(tree, &shared);
            }
        }
        for (table, rows) in tables {
            if let Some(groups) = routes.rows.get(&table) {
                for (&(reader, aspect), postures) in groups {
                    let audience = at.map(|at| reader.on(branch, at));
                    hits.route(home, roots, audience, (aspect, postures), &rows, changes);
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
        (aspect, postures): (SchemaAspectId, &Postures),
        rows: &ChangedRows,
        changes: &[RowChange],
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
                    let touched = Touched::from_changes(&home.shared.schema, Some(branch), changes);
                    if home.sees_any(audience, roots, &touched)? != super::Impact::Hidden {
                        return Ok(None);
                    }
                }
                let Some(tree) = postures.get(&published) else {
                    return Ok(None);
                };
                let shape = home.shared.schema.aspect(aspect)?.shape();
                let left = Probe {
                    rows: &old.snapshot.rows,
                    disclosure: before,
                };
                let right = Probe {
                    rows: &new.snapshot.rows,
                    disclosure: after,
                };
                for (&entity, positions) in rows {
                    let values = probes((&left, &right), entity, aspect, &shape);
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
        for (&held, tree) in postures {
            if Some(held) != stable {
                for id in tree.members() {
                    self.widened += 1;
                    self.full(id);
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

/// Absent entities supply no key. A move between placements, a hidden
/// field or an unreadable cell keeps this entity on the ordinary path.
fn probes(
    (old, new): (&Probe<'_>, &Probe<'_>),
    entity: EntityId,
    aspect: SchemaAspectId,
    shape: &RowShape,
) -> Option<[Option<i64>; 2]> {
    let was = old.rows.placement(entity).ok()?;
    let now = new.rows.placement(entity).ok()?;
    if was.zip(now).is_some_and(|(a, b)| a != b) || (was.is_none() && now.is_none()) {
        return None;
    }
    let read = |side: &Probe<'_>, at: DirectoryRow| {
        let row = RowRef::new(entity, at.scope);
        if side.disclosure.row(row, shape).ok()?.field_access(0) != FieldAccess::Observed {
            return None;
        }
        let cell = side.rows.get(&aspect_key(at, entity, aspect)).ok()??;
        int_at(Some(cell.cell()), 0)
    };
    Some([
        match was {
            Some(at) => Some(read(old, at)?),
            None => None,
        },
        match now {
            Some(at) => Some(read(new, at)?),
            None => None,
        },
    ])
}
