//! A world of sheets for the co-disclosure suites: each sheet owns the
//! cells of its cluster, which are disclosed with it. A cell's derived
//! `PEEK` shows whatever entity its `POINTS` names, and its `NAMED` how a
//! held name resolves, and its `WALKED` how many cells a walk over `NEAR`
//! from it enters; a sheet's derived `SUM` totals the cells of the
//! cluster its `SCANNED` names. `LOOSE` rows belong to no class, nor do
//! `SCANNER` rows, whose derived `LOOSE_SUM` scans a cluster.

use std::sync::{Arc, Mutex};

use worth_authz::{FieldPolicy, RebacPolicy};
use worth_home::Home;
use worth_id::{EntityId, SchemaAspectId, ScopeKey, TableId};
use worth_relational::{
    AspectDecl, DerivedDecl, DerivedOutput, DerivedReads, EdgeDirection, EntityName, Error,
    NameSelection, NameSpec, NamingScheme, RelationDecl, ResolvedName, Schema, SchemaBuilder, Tx,
    Unproduced, MAIN,
};
use worth_store::RamDisk;
use worth_value::{DeleteRule, GraphLaw, ManualClock, Value};

use super::classes::Class;
use super::fixture::{clock, open, SCOPE};

pub(super) const SHEET: TableId = TableId::new(70);
pub(super) const CELL: TableId = TableId::new(71);
pub(super) const LOOSE: TableId = TableId::new(72);
pub(super) const SCANNER: TableId = TableId::new(73);
pub(super) const VALUE: SchemaAspectId = SchemaAspectId::new(70);
/// The entity a cell's `PEEK` shows.
pub(super) const POINTS: SchemaAspectId = SchemaAspectId::new(71);
/// Derived: the `VALUE` or `TITLE` of the entity `POINTS` names; `-1` when
/// it reads as absent, `-2` when nothing is named.
pub(super) const PEEK: SchemaAspectId = SchemaAspectId::new(72);
pub(super) const TITLE: SchemaAspectId = SchemaAspectId::new(73);
/// The cluster a sheet's `SUM` totals.
pub(super) const SCANNED: SchemaAspectId = SchemaAspectId::new(74);
/// Derived: the sum of `VALUE` over the cluster `SCANNED` names.
pub(super) const SUM: SchemaAspectId = SchemaAspectId::new(75);
/// Derived: `1` when the held name resolves exactly, `-1` retired, `0`
/// otherwise, `-2` when resolution refuses it as never born; plus `10`
/// when the entity `POINTS` names has a name.
pub(super) const NAMED: SchemaAspectId = SchemaAspectId::new(76);
/// Derived on a scanner: the sum of `VALUE` over `LOOSE_CLUSTER`, where
/// scanners are placed.
pub(super) const LOOSE_SUM: SchemaAspectId = SchemaAspectId::new(77);
pub(super) const LOOSE_CLUSTER: u64 = 9;
/// Derived: how many entities a walk out over `NEAR` from the cell enters.
pub(super) const WALKED: SchemaAspectId = SchemaAspectId::new(78);
/// Cell -> cell, across scopes and clusters.
pub(super) const NEAR: u32 = 74;
pub(super) const CELLS: Class = Class {
    child: CELL,
    owner: SHEET,
    via: 70,
};
pub(super) const NAMES: u32 = 1;
/// Cell names that split into parts `1` and `2`.
pub(super) const PARTS: u32 = 2;
/// A scope apart from `SCOPE`.
pub(super) const HIDDEN: ScopeKey = ScopeKey::__from_raw_storage(2);

/// The name a cell's `NAMED` resolves.
pub(super) type Held = Arc<Mutex<Option<EntityName>>>;

pub(super) fn int(value: i64) -> Vec<Value> {
    vec![Value::Int(value)]
}

fn int_of(fields: Option<Arc<[Value]>>) -> Option<i64> {
    match fields.as_deref().and_then(|fields| fields.first()) {
        Some(Value::Int(value)) => Some(*value),
        _ => None,
    }
}

fn peek(reads: &mut DerivedReads<'_, '_>, cell: EntityId) -> Result<i64, Unproduced> {
    let Some(target) = reads.follow(cell, POINTS, 0)? else {
        return Ok(-2);
    };
    if !reads.exists(target)? {
        return Ok(-1);
    }
    let value = int_of(reads.get(target, VALUE)?);
    Ok(value.or(int_of(reads.get(target, TITLE)?)).unwrap_or(0))
}

fn sum(reads: &mut DerivedReads<'_, '_>, cluster: u64) -> Result<i64, Unproduced> {
    let mut total = 0;
    reads.scan_cluster(cluster, VALUE, |_, fields| {
        total += int_of(Some(fields.into())).unwrap_or(0);
    })?;
    Ok(total)
}

fn named(reads: &mut DerivedReads<'_, '_>, cell: EntityId, held: &Held) -> Result<i64, Unproduced> {
    let pointed = match reads.follow(cell, POINTS, 0)? {
        Some(target) => reads.name_of(target)?.map_or(0, |_| 10),
        None => 0,
    };
    let Some(name) = *held.lock().unwrap() else {
        return Ok(pointed);
    };
    Ok(pointed
        + match reads.resolve(name, NameSelection::Exact) {
            Ok(ResolvedName::Exact(_)) => 1,
            Ok(ResolvedName::Retired { .. }) => -1,
            Ok(_) => 0,
            Err(_) => -2,
        })
}

fn output(value: i64) -> Result<DerivedOutput, Unproduced> {
    Ok(DerivedOutput::Inline(int(value)))
}

/// The tables and fields, before the class is declared.
pub(super) fn tables() -> SchemaBuilder {
    let open = [FieldPolicy::Open];
    let tables = Schema::builder().table(SHEET).table(CELL).table(LOOSE);
    let mut builder = (tables.table(SCANNER)).naming(NamingScheme::new(NAMES));
    for (aspect, table) in [
        (VALUE, CELL),
        (POINTS, CELL),
        (PEEK, CELL),
        (NAMED, CELL),
        (WALKED, CELL),
        (TITLE, SHEET),
        (SCANNED, SHEET),
        (SUM, SHEET),
        (LOOSE_SUM, SCANNER),
    ] {
        builder = builder.aspect(AspectDecl::fields(aspect, table, &open));
    }
    builder
}

/// The sheets program; without `classed`, its cells are disclosed with
/// nothing but themselves.
fn schema(held: &Held, classed: bool) -> Schema {
    let held = held.clone();
    let tables = tables().naming(NamingScheme::new(PARTS).split_into(&[1, 2]));
    let classes = match classed {
        true => CELLS.declare(tables),
        false => tables.relation(CELLS.relation()),
    };
    classes
        .policy(CELLS.inherited(RebacPolicy::new()))
        .derived(DerivedDecl::tracked(PEEK, |reads, cell| {
            output(peek(reads, cell)?)
        }))
        .derived(DerivedDecl::tracked(NAMED, move |reads, cell| {
            output(named(reads, cell, &held)?)
        }))
        .derived(DerivedDecl::tracked(SUM, |reads, sheet| {
            let Some(cluster) = int_of(reads.get(sheet, SCANNED)?) else {
                return output(0);
            };
            output(sum(reads, u64::try_from(cluster).unwrap_or(0))?)
        }))
        .relation(RelationDecl::new(NEAR, CELL, CELL).laws(&[
            GraphLaw::CrossContext,
            GraphLaw::OnDelete(DeleteRule::Detach),
        ]))
        .derived(DerivedDecl::tracked(WALKED, |reads, cell| {
            let walked = reads.walk(NEAR, EdgeDirection::Out, cell)?;
            output(i64::try_from(walked.len()).unwrap_or(0))
        }))
        .derived(DerivedDecl::tracked(LOOSE_SUM, |reads, _| {
            output(sum(reads, LOOSE_CLUSTER)?)
        }))
        .build()
        .expect("the sheets schema is valid")
}

/// One home of sheets, and the name its cells resolve.
pub(super) struct World {
    pub(super) home: Home,
    pub(super) held: Held,
}

impl World {
    pub(super) fn new() -> Self {
        Self::on(&RamDisk::new(), &clock(), true)
    }

    /// The home on `disk`, opened with or without the sheets' class.
    pub(super) fn on(disk: &RamDisk, clock: &Arc<ManualClock>, classed: bool) -> Self {
        let held = Held::default();
        let home = open(disk, schema(&held, classed), clock);
        Self { home, held }
    }

    /// Commits `action` on `MAIN`.
    pub(super) fn act<R>(&self, action: impl FnOnce(&mut Tx) -> Result<R, Error>) -> R {
        self.home.act(MAIN, action).expect("the act commits").0
    }

    /// `aspect` of `entity` as an integer, `i64::MIN` when absent.
    pub(super) fn shown(&self, entity: EntityId, aspect: SchemaAspectId) -> i64 {
        let fields = self.act(|tx| tx.get(entity, aspect));
        int_of(fields.map(Arc::from)).unwrap_or(i64::MIN)
    }
}

/// A cell of `value` on the sheet of `cluster`, in `scope`.
pub(super) fn cell(
    tx: &mut Tx,
    cluster: u64,
    scope: ScopeKey,
    value: i64,
) -> Result<EntityId, Error> {
    let cell = CELLS.create(tx, cluster, scope)?;
    tx.put(cell, VALUE, int(value))?;
    Ok(cell)
}

/// A cell of `value` on the sheet of `cluster`, named `occurrence`.
pub(super) fn named_cell(
    tx: &mut Tx,
    cluster: u64,
    scope: ScopeKey,
    occurrence: &str,
) -> Result<(EntityId, EntityName), Error> {
    let spec = NameSpec::new(NAMES, occurrence.as_bytes());
    let (cell, name, _) = tx.create_named(CELL, cluster, scope, &spec)?;
    CELLS.adopt(tx, cell, cluster, scope)?;
    tx.put(cell, VALUE, int(1))?;
    Ok((cell, name))
}

/// A cell of the sheet of `cluster` whose `PEEK` shows `target`.
pub(super) fn observer(tx: &mut Tx, cluster: u64, target: EntityId) -> Result<EntityId, Error> {
    let cell = CELLS.create(tx, cluster, SCOPE)?;
    tx.put(cell, POINTS, vec![Value::Entity(target)])?;
    Ok(cell)
}
