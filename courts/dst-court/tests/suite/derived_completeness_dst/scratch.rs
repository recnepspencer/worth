//! What a branch holds, and what a home that was only ever given the
//! branch's inputs holds. The rebuilt home knows no history: one commit
//! settles every output from nothing.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use worth_authz::{Ability, Grant, GrantTarget, Rights};
use worth_home::{Home, HomeConfig};
use worth_id::{BranchId, EntityId, SchemaAspectId, ScopeKey, TableId};
use worth_relational::{EdgeDirection, Error, Tx, MAIN};
use worth_store::{RamDisk, RamMedia};
use worth_value::{ManualClock, Timestamp, Value};

use super::boxes::{standing, ANYWHERE, MET, MET_EARLIER};
use super::declared::{
    cluster, schema, CELL_OF, CHAIN, ITEM_AT, ITEM_FROM, ITEM_OWNER, MADE, NEAREST, PEEK, PLACED,
    TALLIED, TALLY_AT, TALLY_OWNER, TOTAL, WALKED,
};
use super::{AUTHORED, CELL, HOME, ITEM, NEAR, OWNER, RANK, READER, SCOPES, SHEET, TALLY};

type Cells = BTreeMap<SchemaAspectId, Vec<Value>>;

/// The authored rows of one branch: every input of every output.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(super) struct Inputs {
    pub(super) rows: BTreeMap<EntityId, (ScopeKey, Cells)>,
    pub(super) near: BTreeSet<(EntityId, EntityId)>,
}

/// What a branch derived from its inputs.
#[derive(Debug, Default, Eq, PartialEq)]
pub(super) struct Outputs {
    pub(super) cells: BTreeMap<(EntityId, SchemaAspectId), Vec<Value>>,
    /// What each emitted row holds and where it is placed. A home mints the
    /// row's identity, so two homes agree on all but that.
    pub(super) emitted: BTreeSet<String>,
    /// Each derived index read whole: its values in order, then its rows.
    indexed: Vec<(Vec<Cells>, BTreeSet<String>)>,
    /// The cells the whole index offers to each standing probe.
    boxes: Vec<Vec<EntityId>>,
}

const DERIVED: [(TableId, &[SchemaAspectId]); 2] = [
    (SHEET, &[TOTAL, TALLIED]),
    (
        CELL,
        &[PEEK, CHAIN, WALKED, PLACED, NEAREST, MADE, MET, MET_EARLIER],
    ),
];
const EMITTED: [(TableId, &[SchemaAspectId]); 2] = [
    (ITEM, &[ITEM_OWNER, ITEM_FROM, ITEM_AT]),
    (TALLY, &[TALLY_OWNER, TALLY_AT]),
];

fn cells(tx: &mut Tx, entity: EntityId, aspects: &[SchemaAspectId]) -> Result<Cells, Error> {
    let mut cells = Cells::new();
    for &aspect in aspects {
        if let Some(fields) = tx.get(entity, aspect)? {
            cells.insert(aspect, fields);
        }
    }
    Ok(cells)
}

/// Lets the reader see every row. Grants reach every branch's scopes.
pub(super) fn admit_reader(tx: &mut Tx) -> Result<(), Error> {
    tx.set_principal(READER, true)?;
    for scope in SCOPES {
        tx.grant(&Grant::allow(
            EntityId::new(TableId::new(91), scope.get(), 0),
            READER,
            Rights::of(&[Ability::Read]),
            GrantTarget::Scope(scope),
        ))?;
    }
    Ok(())
}

/// Reads `branch`'s head whole.
pub(super) fn held(home: &Home, branch: BranchId) -> Result<(Inputs, Outputs), Error> {
    let view = home.view(branch, READER, None)?;
    let mut tx = home.begin(branch, None)?;
    let (mut inputs, mut outputs) = (Inputs::default(), Outputs::default());
    let placed = |tx: &mut Tx, entity| {
        tx.scope_of(entity)
            .map(|scope| scope.expect("a listed row is placed"))
    };
    for (table, aspects) in AUTHORED {
        for entity in view.entities(table, None)? {
            let scope = placed(&mut tx, entity)?;
            let row = (scope, cells(&mut tx, entity, aspects)?);
            inputs.rows.insert(entity, row);
        }
    }
    let found = view.entities(CELL, None)?;
    let near = view.adjacent_many((NEAR, EdgeDirection::Out), &found, usize::MAX)?;
    inputs.near.extend(near.0);
    for (table, aspects) in DERIVED {
        for entity in view.entities(table, None)? {
            for (aspect, fields) in cells(&mut tx, entity, aspects)? {
                outputs.cells.insert((entity, aspect), fields);
            }
        }
    }
    for (table, aspects) in EMITTED {
        for entity in view.entities(table, None)? {
            let scope = placed(&mut tx, entity)?;
            let row = format!(
                "{table:?} in {scope:?}: {:?}",
                cells(&mut tx, entity, aspects)?
            );
            let twice = !outputs.emitted.insert(row);
            assert!(!twice, "one writer emitted {entity:?} twice");
        }
    }
    for (aspect, names) in [(PLACED, &[OWNER, RANK][..]), (ITEM_AT, &[ITEM_FROM])] {
        let whole = Value::Int(i64::MIN)..=Value::Int(i64::MAX);
        let (mut values, mut rows) = (Vec::new(), BTreeSet::new());
        for entity in view.ordered(aspect, 0, whole)? {
            values.push(cells(&mut tx, entity, &[aspect])?);
            rows.insert(format!("{:?}", cells(&mut tx, entity, names)?));
        }
        outputs.indexed.push((values, rows));
    }
    for area in standing() {
        outputs.boxes.push(tx.spatial(ANYWHERE, &area)?);
    }
    Ok((inputs, outputs))
}

impl Inputs {
    /// Writes every input into a transaction on an empty branch.
    fn write(&self, tx: &mut Tx) -> Result<(), Error> {
        for (entity, (scope, _)) in self.of(SHEET) {
            tx.insert(*entity, cluster(*entity), *scope)?;
        }
        for (entity, (scope, _)) in self.of(CELL) {
            let sheet = self.sheet_of(*entity).expect("a cell has a sheet");
            tx.insert(*entity, cluster(sheet), *scope)?;
            tx.relate(CELL_OF, *entity, sheet)?;
        }
        for (entity, (_, cells)) in &self.rows {
            for (aspect, fields) in cells {
                tx.put(*entity, *aspect, fields.clone())?;
            }
        }
        (self.near.iter()).try_for_each(|(from, to)| tx.relate(NEAR, *from, *to))
    }

    pub(super) fn of(
        &self,
        table: TableId,
    ) -> impl Iterator<Item = (&EntityId, &(ScopeKey, Cells))> {
        (self.rows.iter()).filter(move |(entity, _)| entity.table() == table)
    }

    /// The sheet that owns cell `row`.
    pub(super) fn sheet_of(&self, row: EntityId) -> Option<EntityId> {
        let (_, cells) = self.rows.get(&row)?;
        match cells.get(&OWNER)?.as_slice() {
            [Value::Entity(sheet)] => Some(*sheet),
            _ => None,
        }
    }

    /// What a home holding these inputs and nothing else derives.
    pub(super) fn recomputed(&self) -> Outputs {
        let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(1)));
        let config = HomeConfig::new(HOME, clock).birth_key(crate::suite::birth_key());
        let (home, _) = Home::open(RamMedia::new(&RamDisk::new()), schema(), config)
            .expect("an empty disk opens");
        home.act(MAIN, |tx| {
            admit_reader(tx)?;
            self.write(tx)
        })
        .expect("an empty home takes the inputs");
        let (inputs, outputs) = held(&home, MAIN).expect("the rebuilt home reads");
        assert_eq!(inputs, *self, "the rebuilt home holds other inputs");
        outputs
    }
}

impl Outputs {
    /// The first output on which the two homes part, for a report that
    /// names it.
    pub(super) fn parting(&self, fresh: &Self) -> Option<String> {
        let keys: BTreeSet<_> = self.cells.keys().chain(fresh.cells.keys()).collect();
        for key in keys {
            let (held, right) = (self.cells.get(key), fresh.cells.get(key));
            if held != right {
                return Some(format!("{key:?} holds {held:?} and derives {right:?}"));
            }
        }
        if self.emitted != fresh.emitted {
            let (held, right) = (&self.emitted, &fresh.emitted);
            return Some(format!("emitted {held:#?} and derives {right:#?}"));
        }
        if self.boxes != fresh.boxes {
            return Some(format!("boxes {:?}, derives {:?}", self.boxes, fresh.boxes));
        }
        (self.indexed != fresh.indexed)
            .then(|| format!("indexes {:?}, derives {:?}", self.indexed, fresh.indexed))
    }
}
