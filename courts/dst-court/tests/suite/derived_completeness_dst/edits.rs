//! Random edits of sheets, cells, pointers and links.

use dst_court::Rng;
use worth_id::{EntityId, SchemaAspectId, ScopeKey, TableId};
use worth_relational::{Error, Tx};
use worth_value::Value;

use super::boxes::{area, floor};
use super::declared::{cluster, int, CELL_OF};
use super::scratch::Inputs;
use super::{AREA, CELL, FLOOR, NEAR, OWNER, POINTS, RANK, SCOPES, SCORE, SHEET, TITLE};

#[derive(Clone, Debug)]
pub(super) enum Edit {
    Sheet(EntityId, ScopeKey, i64),
    Cell {
        cell: EntityId,
        sheet: EntityId,
        rank: u64,
        fields: Vec<(SchemaAspectId, Vec<Value>)>,
    },
    /// A cell of one sheet starts again under another as `into`, at a rank
    /// of its own: branches that each did so may merge.
    Rehome {
        cell: EntityId,
        into: EntityId,
        sheet: EntityId,
        rank: u64,
    },
    Put(EntityId, SchemaAspectId, Vec<Value>),
    Remove(EntityId, SchemaAspectId),
    Near(EntityId, EntityId, bool),
    Move(EntityId, ScopeKey),
    Delete(EntityId),
}

/// The slots handed out so far; none is ever used twice.
#[derive(Debug, Default)]
pub(super) struct Slots(u64);

impl Slots {
    fn next(&mut self, table: TableId) -> EntityId {
        self.0 += 1;
        EntityId::new(table, self.0, 0)
    }
}

fn score(rng: &mut Rng) -> Vec<Value> {
    int(i64::try_from(rng.below(16)).expect("a small number") - 4)
}

/// A live target must share the cell's disclosure class. An absent target is a miss.
fn pointer(rng: &mut Rng, inputs: &Inputs, sheet: EntityId) -> Vec<Value> {
    let mut pool: Vec<EntityId> = inputs.rows.keys().copied().collect();
    pool.retain(|row| *row == sheet || inputs.sheet_of(*row) == Some(sheet));
    let never = EntityId::new(CELL, 1 << 40, 0);
    let target = if rng.chance(1, 12) {
        None
    } else {
        rng.pick(&pool)
    };
    vec![Value::Entity(target.copied().unwrap_or(never))]
}

impl Edit {
    pub(super) fn random(rng: &mut Rng, slots: &mut Slots, inputs: &Inputs) -> Self {
        let sheets: Vec<EntityId> = inputs.of(SHEET).map(|(id, _)| *id).collect();
        let cells: Vec<EntityId> = inputs.of(CELL).map(|(id, _)| *id).collect();
        let Some(&sheet) = rng.pick(&sheets) else {
            return Self::sheet(rng, slots);
        };
        if cells.len() < 3 || (cells.len() < 12 && rng.chance(1, 5)) {
            return Self::cell(rng, slots, inputs, sheet);
        }
        let cell = *rng.pick(&cells).expect("there are cells");
        let home = inputs.sheet_of(cell).expect("a cell has a sheet");
        match rng.weighted(&[8, 3, 4, 4, 2, 4, 2, 2, 8, 3, 2, 1]) {
            0 => Self::Put(cell, SCORE, score(rng)),
            1 => Self::Put(sheet, TITLE, score(rng)),
            2 => Self::Put(cell, POINTS, pointer(rng, inputs, home)),
            3 => Self::Put(cell, RANK, vec![Value::UInt(rank(rng))]),
            4 => {
                let fields = [SCORE, POINTS, AREA, FLOOR];
                let aspect = *rng.pick(&fields).expect("four aspects");
                Self::Remove(cell, aspect)
            }
            5 => {
                let kin = |to: &EntityId| inputs.sheet_of(*to) == Some(home);
                let kin: Vec<EntityId> = cells.iter().copied().filter(kin).collect();
                let to = *rng.pick(&kin).expect("the cell itself");
                Self::Near(cell, to, !inputs.near.contains(&(cell, to)))
            }
            6 => Self::Move(sheet, *rng.pick(&SCOPES).expect("two scopes")),
            7 => Self::Delete(cell),
            8 => Self::Put(cell, AREA, area(rng)),
            9 => Self::Put(cell, FLOOR, floor(rng)),
            10 => Self::Rehome {
                cell,
                into: slots.next(CELL),
                sheet,
                rank: rank(rng),
            },
            _ if sheets.len() < 2 => Self::sheet(rng, slots),
            _ => Self::Delete(sheet),
        }
    }

    /// Add a new dependency on a changing number from another cell of its sheet.
    pub(super) fn new_reader(rng: &mut Rng, inputs: &Inputs, written: &[Self]) -> Option<Self> {
        let row = written.iter().find_map(|edit| match edit {
            Self::Put(row, SCORE | TITLE, _) => Some(*row),
            _ => None,
        })?;
        let sheet = inputs.sheet_of(row).unwrap_or(row);
        let readers: Vec<EntityId> = inputs
            .of(CELL)
            .filter(|(cell, (_, fields))| {
                **cell != row
                    && inputs.sheet_of(**cell) == Some(sheet)
                    && fields.get(&POINTS).map(Vec::as_slice) != Some(&[Value::Entity(row)])
            })
            .map(|(id, _)| *id)
            .collect();
        let reader = *rng.pick(&readers)?;
        Some(Self::Put(reader, POINTS, vec![Value::Entity(row)]))
    }

    pub(super) fn sheet(rng: &mut Rng, slots: &mut Slots) -> Self {
        let scope = *rng.pick(&SCOPES).expect("two scopes");
        let title = i64::try_from(rng.below(4)).expect("a small number");
        Self::Sheet(slots.next(SHEET), scope, title)
    }

    pub(super) fn cell(rng: &mut Rng, slots: &mut Slots, inputs: &Inputs, sheet: EntityId) -> Self {
        let mut fields = vec![(SCORE, score(rng))];
        if rng.chance(3, 4) {
            fields.extend([(AREA, area(rng)), (FLOOR, floor(rng))]);
        }
        if rng.chance(2, 3) {
            fields.push((POINTS, pointer(rng, inputs, sheet)));
        }
        Self::Cell {
            cell: slots.next(CELL),
            sheet,
            rank: rank(rng),
            fields,
        }
    }

    /// The rows the edit needs, one of which an earlier edit of the same
    /// transaction may have deleted.
    fn needs(&self) -> Vec<EntityId> {
        match self {
            Self::Sheet(..) => Vec::new(),
            Self::Cell { sheet, .. } => vec![*sheet],
            Self::Rehome { cell, sheet, .. } => vec![*cell, *sheet],
            Self::Near(from, to, _) => vec![*from, *to],
            Self::Put(row, ..) | Self::Remove(row, _) => vec![*row],
            Self::Move(row, _) | Self::Delete(row) => vec![*row],
        }
    }

    pub(super) fn write(&self, tx: &mut Tx) -> Result<(), Error> {
        for row in self.needs() {
            if !tx.exists(row)? {
                return Ok(());
            }
        }
        match self {
            Self::Sheet(sheet, scope, title) => {
                tx.insert(*sheet, cluster(*sheet), *scope)?;
                tx.put(*sheet, TITLE, int(*title))
            }
            Self::Cell {
                cell,
                sheet,
                rank,
                fields,
            } => {
                let scope = tx.scope_of(*sheet)?.expect("the sheet was there");
                tx.insert(*cell, cluster(*sheet), scope)?;
                tx.relate(CELL_OF, *cell, *sheet)?;
                tx.put(*cell, OWNER, vec![Value::Entity(*sheet)])?;
                tx.put(*cell, RANK, vec![Value::UInt(*rank)])?;
                (fields.iter())
                    .try_for_each(|(aspect, value)| tx.put(*cell, *aspect, value.clone()))
            }
            Self::Rehome {
                cell,
                into,
                sheet,
                rank,
            } => {
                let mut fields = vec![(RANK, vec![Value::UInt(*rank)])];
                // A pointer into the old sheet cannot follow the cell across classes.
                if tx.get(*cell, OWNER)?.as_deref() == Some(&[Value::Entity(*sheet)]) {
                    fields.extend(tx.get(*cell, POINTS)?.map(|value| (POINTS, value)));
                }
                for aspect in [SCORE, AREA, FLOOR] {
                    fields.extend(tx.get(*cell, aspect)?.map(|value| (aspect, value)));
                }
                tx.delete(*cell)?;
                let scope = tx.scope_of(*sheet)?.expect("the sheet was there");
                tx.insert(*into, cluster(*sheet), scope)?;
                tx.relate(CELL_OF, *into, *sheet)?;
                tx.put(*into, OWNER, vec![Value::Entity(*sheet)])?;
                (fields.into_iter()).try_for_each(|(aspect, value)| tx.put(*into, aspect, value))
            }
            Self::Put(row, aspect, fields) => tx.put(*row, *aspect, fields.clone()),
            Self::Remove(row, aspect) => tx.remove(*row, *aspect),
            Self::Near(from, to, true) => tx.relate(NEAR, *from, *to),
            Self::Near(from, to, false) => tx.unrelate(NEAR, *from, *to),
            Self::Move(sheet, scope) => tx.move_scope(*sheet, *scope),
            Self::Delete(row) => tx.delete(*row).map(drop),
        }
    }
}

pub(super) fn write_all(tx: &mut Tx, edits: &[Edit]) -> Result<(), Error> {
    edits.iter().try_for_each(|edit| edit.write(tx))
}

/// A rank no other subject draws: two alike in one sheet are refused.
fn rank(rng: &mut Rng) -> u64 {
    1 + rng.below(1 << 40)
}
