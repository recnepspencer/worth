//! Range subscriptions: a subscription narrowed to rows whose disclosed
//! `Int` field lies in a range, matched against each commit's changes by
//! stabbing the inverse predicate tree of every watched field.

use std::collections::BTreeMap;

use worth_authz::{DisclosedRow, Disclosure, FieldAccess, RowRef, RowShape};
use worth_id::{BranchId, EntityId, SchemaAspectId, TableId};
use worth_value::{Timestamp, Value};

use super::release::moved;
use super::{Home, Live, Touched};
use crate::commit::DbRoot;
use crate::indexes::InversePredicates;
use crate::rows::{aspect_key, DirectoryRow, RowChange, RowSpace, RESERVED_CLUSTERS};
use crate::view::{posture_of, AuthorityPosture, Reader};
use crate::Error;

/// Aspect ranges examine the changed cell. Row predicates examine both
/// heads of the entity even if only a different aspect changed.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(super) enum RangeKey {
    Aspect(SchemaAspectId, usize),
    Row(BranchId, Reader, TableId, SchemaAspectId),
}

/// An `Int` field range a subscription narrows to.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct FieldRange {
    pub(super) key: RangeKey,
    pub(super) low: i64,
    pub(super) high: i64,
}

impl FieldRange {
    /// Whether the audience observes the watched field of `row`, and its
    /// value lies in the range. A withheld field never matches, so a range
    /// decides nothing from values the audience may not see.
    pub(super) fn holds(&self, field: usize, row: Option<&DisclosedRow>) -> bool {
        match row.and_then(|row| row.field(field)?.value()) {
            Some(Value::Int(value)) => (self.low..=self.high).contains(value),
            _ => false,
        }
    }
}

fn int_at(fields: Option<&[Value]>, field: usize) -> Option<i64> {
    let Value::Int(value) = fields?.get(field)? else {
        return None;
    };
    Some(*value)
}

/// Positions in this delta, never raw values or cross-reader deliveries.
#[derive(Default)]
pub(super) struct Matches {
    moves: Vec<usize>,
    stable: BTreeMap<RangeKey, AuthorityPosture>,
    by_watch: BTreeMap<u64, Vec<usize>>,
    uncertain: BTreeMap<RangeKey, Vec<usize>>,
}

impl Matches {
    fn add(&mut self, tree: &InversePredicates, values: [Option<i64>; 2], positions: &[usize]) {
        let mut hit: Vec<_> = values
            .into_iter()
            .flatten()
            .flat_map(|v| tree.stab(v))
            .collect();
        hit.sort_unstable();
        hit.dedup();
        for id in hit {
            self.by_watch
                .entry(id)
                .or_default()
                .extend_from_slice(positions);
        }
    }

    /// A missing decision retains the whole footprint. In particular an
    /// unknown disclosure must lag both matching and nonmatching watches.
    pub(super) fn candidates(
        &self,
        id: u64,
        range: Option<FieldRange>,
        posture: AuthorityPosture,
        changes: &[RowChange],
    ) -> Option<Vec<RowChange>> {
        let range = range?;
        if matches!(range.key, RangeKey::Row(..)) && self.stable.get(&range.key) != Some(&posture) {
            return None;
        }
        let hits = self.by_watch.get(&id);
        let fallback = match range.key {
            RangeKey::Aspect(..) => Some(&self.moves),
            RangeKey::Row(..) => self.uncertain.get(&range.key),
        };
        Some(
            hits.into_iter()
                .chain(fallback)
                .flatten()
                .filter_map(|&i| changes.get(i))
                .cloned()
                .collect(),
        )
    }
}

type ChangedRows = BTreeMap<EntityId, Vec<usize>>;

impl Live {
    pub(super) fn register(&mut self, id: u64, range: FieldRange) -> Result<(), Error> {
        self.ranges
            .entry(range.key)
            .or_default()
            .register(id, range.low, range.high)
    }

    pub(super) fn unregister(&mut self, id: u64, range: FieldRange) {
        if let Some(tree) = self.ranges.get_mut(&range.key) {
            tree.unregister(id, range.low);
            if tree.is_empty() {
                self.ranges.remove(&range.key);
            }
        }
    }

    /// Group the changed aspects once. Every equality tree belongs to
    /// one audience, so no other reader's visibility can select its rows.
    pub(super) fn matched(
        &self,
        home: &Home,
        branch: BranchId,
        roots: (&DbRoot, &DbRoot),
        changes: &[RowChange],
        at: Option<Timestamp>,
    ) -> Matches {
        let mut hits = Matches::default();
        if self.ranges.is_empty() {
            return hits;
        }
        let mut tables = BTreeMap::<TableId, ChangedRows>::new();
        let mut predicates = Vec::new();
        for (&key, tree) in self.ranges.iter().rev() {
            let RangeKey::Row(on, _, table, _) = key else {
                break;
            };
            if on == branch {
                predicates.push((key, tree));
                tables.entry(table).or_default();
            }
        }
        for (pos, change) in changes.iter().enumerate() {
            let aspect = |field| RangeKey::Aspect(change.key.aspect(), field);
            for (key, tree) in self.ranges.range(aspect(0)..=aspect(usize::MAX)) {
                let RangeKey::Aspect(_, field) = *key else {
                    continue;
                };
                hits.add(
                    tree,
                    [
                        int_at(change.before.as_ref().map(|r| r.cell().as_ref()), field),
                        int_at(change.after.as_deref(), field),
                    ],
                    &[pos],
                );
            }
            let entity = change.key.entity();
            let placement = moved(change);
            if placement {
                hits.moves.push(pos);
            }
            if (change.key.cluster() < RESERVED_CLUSTERS || placement)
                && let Some(rows) = tables.get_mut(&entity.table())
            {
                rows.entry(entity).or_default().push(pos);
            }
        }
        if let Some(at) = at {
            for (key, tree) in predicates {
                let RangeKey::Row(_, _, table, _) = key else {
                    continue;
                };
                if let Some(rows) = tables.get(&table).filter(|rows| !rows.is_empty()) {
                    hits.route(home, roots, at, (key, tree), rows, changes);
                }
            }
        }
        hits
    }
}

impl Matches {
    /// Stab before and after even on a rank-only update. Publish a
    /// decision only once both heads' authorization facts have settled.
    fn route(
        &mut self,
        home: &Home,
        roots: (&DbRoot, &DbRoot),
        at: Timestamp,
        (key, tree): (RangeKey, &InversePredicates),
        rows: &ChangedRows,
        changes: &[RowChange],
    ) {
        let RangeKey::Row(branch, reader, _, aspect) = key else {
            return;
        };
        let audience = reader.on(branch, at);
        let policy = home.shared.schema.policy();
        let result = home.with_live_disclosures(audience, roots, |(old, new), (before, after)| {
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
                if home.sees_any(audience, roots, &touched)? {
                    return Ok(None);
                }
            }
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
                    None => self
                        .uncertain
                        .entry(key)
                        .or_default()
                        .extend_from_slice(positions),
                }
            }
            // Publication already reconciled the watch under the live lock.
            // A silently adopted epoch therefore matches the new head.
            Ok(Some(published))
        });
        if let Ok(Some(posture)) = result {
            self.stable.insert(key, posture);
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
