//! What a reader sees that could not be decided. An undecided input of a
//! join has no box, so no pair can carry its gap: a page asks every producer
//! its rows were settled from, each about the same partition.
use std::collections::{BTreeMap, BTreeSet};

use worth_id::{EntityId, SchemaAspectId, TableId};
use worth_query_decl::lowering::WitnessedProducer;
use worth_relational::{PageRoutes, ReadView, WatchFootprint};
use worth_value::{decode_admitted, DecodeBudget, Value};

use crate::Error;
use worth_query_settle::{End, Lowered, Settling, UndecidedReason};

#[derive(Debug, Clone, Eq, PartialEq)]
// v2-guard: plain-data
pub struct Gap {
    pub producer: &'static str,
    pub key: Vec<u8>,
    pub reason: UndecidedReason,
}

impl Gap {
    /// The evidence `W` left this row undecided with. A gap of another
    /// producer, or one the platform found, holds none.
    pub fn refusal<W: WitnessedProducer>(&self) -> Result<Option<W::Refusal>, Error> {
        match &self.reason {
            UndecidedReason::Refused(refusal) if self.producer == W::NAME => {
                Ok(Some(refusal.decode()?))
            }
            UndecidedReason::Refused(_)
            | UndecidedReason::Ancestor
            | UndecidedReason::Input
            | UndecidedReason::Cycle
            | UndecidedReason::TooDeep
            | UndecidedReason::MissingTerminal => Ok(None),
        }
    }
}

pub(super) fn corrupt() -> Error {
    worth_relational::Error::Corrupt("settled status").into()
}

/// Why `row` has no value, if its producer could not decide it.
fn undecided(view: &ReadView, by: &Settling, row: EntityId) -> Result<Option<Gap>, Error> {
    let Some(status) = view.get(row, by.status())? else {
        return Ok(None);
    };
    let cell = |at| status.field(at).and_then(|field| field.value());
    let (Some(Value::Bytes(key)), Some(Value::Bytes(reason))) = (cell(0), cell(1)) else {
        return Err(corrupt());
    };
    Ok(Some(Gap {
        producer: by.producer(),
        key: key.as_bytes().to_vec(),
        reason: decode_admitted(reason.as_bytes(), DecodeBudget::STORED).map_err(|_| corrupt())?,
    }))
}

/// Settled rows of one table by the sides of their key that are known.
#[derive(Clone, Eq, Ord, PartialEq, PartialOrd)]
struct Asked {
    table: TableId,
    sides: BTreeMap<usize, EntityId>,
}

/// The gaps of one page, and what is still to be asked for them.
struct Search<'a> {
    view: &'a ReadView,
    routes: &'a mut PageRoutes,
    lowered: &'a Lowered,
    asked: Vec<Asked>,
    seen: BTreeSet<Asked>,
    followed: BTreeSet<EntityId>,
    gaps: BTreeMap<(&'static str, Vec<u8>), Gap>,
    /// Undecided paths below another, by their table and root.
    below: BTreeMap<(TableId, EntityId), BTreeSet<Vec<u8>>>,
}

/// Every visible gap that could hide a row of `table` naming `key` on one of
/// `sides`, in producer and key order.
pub(super) fn coverage(
    view: &ReadView,
    lowered: &Lowered,
    (table, sides, key): (TableId, &[usize], EntityId),
    routes: &mut PageRoutes,
) -> Result<Vec<Gap>, Error> {
    coverage_for(
        view,
        lowered,
        sides.iter().map(|&side| (table, side, key)),
        routes,
    )
}

pub(super) fn coverage_for(
    view: &ReadView,
    lowered: &Lowered,
    ends: impl Iterator<Item = (TableId, usize, EntityId)>,
    routes: &mut PageRoutes,
) -> Result<Vec<Gap>, Error> {
    let asked = ends.map(|(table, side, key)| Asked {
        table,
        sides: BTreeMap::from([(side, key)]),
    });
    let mut search = Search {
        view,
        lowered,
        routes,
        asked: asked.collect(),
        seen: BTreeSet::new(),
        followed: BTreeSet::new(),
        gaps: BTreeMap::new(),
        below: BTreeMap::new(),
    };
    while let Some(next) = search.asked.pop() {
        if search.seen.insert(next.clone()) {
            search.answer(&next)?;
        }
    }
    search.ancestors()?;
    Ok(search.gaps.into_values().collect())
}

impl Search<'_> {
    fn entity(&mut self, row: EntityId, field: SchemaAspectId) -> Result<Option<EntityId>, Error> {
        self.routes.field(row, field);
        let cell = self.view.get(row, field)?;
        let value = cell.as_ref().and_then(|cell| cell.field(0)?.value());
        let Some(Value::Entity(id)) = value else {
            return Ok(None);
        };
        Ok(Some(*id))
    }

    fn answer(&mut self, asked: &Asked) -> Result<(), Error> {
        let lowered = self.lowered;
        let (Some(by), Some((&side, &key))) =
            (lowered.settling(asked.table), asked.sides.first_key_value())
        else {
            return Ok(());
        };
        self.routes.posting(by.gap(side), key);
        let value = Value::Entity(key);
        for row in self.view.ordered(by.gap(side), 0, value.clone()..=value)? {
            if self.names(by, row, asked)? {
                self.follow(by.table(), row)?;
            }
        }
        for (&side, &key) in &asked.sides {
            if let Some(own) = by.ends().get(side) {
                self.follow(own.table(), key)?;
            }
        }
        // With one end known, the other may be any row it meets.
        let mut unknown = (0..by.ends().len()).filter(|side| !asked.sides.contains_key(side));
        let other = unknown.next().and_then(|side| by.ends().get(side));
        if let (Some(own), Some(other)) = (by.ends().get(side), other) {
            self.partners(own, key, other)?;
        }
        Ok(())
    }

    /// Whether `row` stands where every side asked for says.
    fn names(&mut self, by: &Settling, row: EntityId, asked: &Asked) -> Result<bool, Error> {
        for (&side, &key) in &asked.sides {
            let field = *by.sides().get(side).ok_or_else(corrupt)?;
            if self.entity(row, field)? != Some(key) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Asks for the settled rows of `other` that `key` would meet: those
    /// with its whole join key, each field of which a settled end has while
    /// it is undecided.
    fn partners(&mut self, own: &End, key: EntityId, other: &End) -> Result<(), Error> {
        let mut sides = BTreeMap::new();
        for (&(field, _), &(_, side)) in own.keys().iter().zip(other.keys()) {
            let (Some(side), Some(shared)) = (side, self.entity(key, field)?) else {
                return Ok(());
            };
            // One side named by two fields can be only one row.
            if sides.insert(side, shared).is_some_and(|was| was != shared) {
                return Ok(());
            }
        }
        if !sides.is_empty() {
            let table = other.table();
            self.asked.push(Asked { table, sides });
        }
        Ok(())
    }

    /// Adds the gap of an undecided `row` and those of the rows it was to be
    /// settled from.
    fn follow(&mut self, table: TableId, row: EntityId) -> Result<(), Error> {
        let mut rows = vec![(table, row)];
        while let Some((table, row)) = rows.pop() {
            let Some(by) = self.lowered.settling(table) else {
                continue;
            };
            if !self.followed.insert(row) {
                continue;
            }
            self.routes.field(row, by.status());
            let Some(gap) = undecided(self.view, by, row)? else {
                continue;
            };
            for (&side, end) in by.sides().iter().zip(by.ends()) {
                rows.extend(self.entity(row, side)?.map(|input| (end.table(), input)));
            }
            if gap.reason == UndecidedReason::Ancestor
                && let Some(&root) = by.sides().first()
                && let Some(root) = self.entity(row, root)?
            {
                let below = self.below.entry((table, root)).or_default();
                below.insert(gap.key.clone());
            }
            self.gaps.insert((gap.producer, gap.key.clone()), gap);
        }
        Ok(())
    }

    /// A path below an undecided one names no reason of its own. The key of
    /// a path begins with the key of each path above it.
    fn ancestors(&mut self) -> Result<(), Error> {
        for ((table, root), below) in std::mem::take(&mut self.below) {
            let by = self.lowered.settling(table).ok_or_else(corrupt)?;
            self.routes.posting(by.gap(0), root);
            let value = Value::Entity(root);
            for row in self.view.ordered(by.gap(0), 0, value.clone()..=value)? {
                self.routes.field(row, by.status());
                let gap = undecided(self.view, by, row)?.ok_or_else(corrupt)?;
                let next = below.range(gap.key.clone()..).next();
                if next.is_some_and(|path| path.starts_with(&gap.key)) {
                    self.gaps.insert((gap.producer, gap.key.clone()), gap);
                }
            }
        }
        Ok(())
    }
}

/// Adds what moves the coverage of a page of `table` to `watch`.
pub(super) fn watched(
    lowered: &Lowered,
    table: TableId,
    mut watch: WatchFootprint,
) -> WatchFootprint {
    let (mut tables, mut seen) = (vec![table], BTreeSet::new());
    while let Some(table) = tables.pop() {
        let Some(by) = lowered.settling(table).filter(|_| seen.insert(table)) else {
            continue;
        };
        watch = watch.with(table, by.status());
        for end in by.ends() {
            for &(key, _) in end.keys() {
                watch = watch.with(end.table(), key);
            }
            tables.push(end.table());
        }
    }
    watch
}
