//! Row edits: random transactions of inserts, writes, aspect removals and
//! deletes (with dangling pointers and outbound effects), applied to the
//! home and to the model alike, and racing transactions that the writer
//! fence must rebase when disjoint and refuse when they wrote one row.

use dst_court::Trace;
use worth_id::{BranchId, EntityId, SchemaAspectId, ScopeKey, TableId};
use worth_relational::{EffectIntent, EffectPayload, Error, Tx};
use worth_value::{InlineBytes, Value};

use super::aggregates::{AMOUNT, BUCKET, PARENT};
use super::classes;
use super::model::{entities, entity_of, int_of, Rows, DIR};
use super::{
    commit_of, int, landed, must, Crash, Sim, BOX, CELL, DOC, FORMULA, NOTE, PRIVATE, PUBLIC, SPAN,
    STAGE, TAGS, TARGET, TEXT, UNSEEN, UPSTREAM, VALUE,
};

pub(super) const WORDS: [&str; 6] = ["alpha", "beta", "gamma", "delta", "omega", "sigma"];

#[derive(Clone, Debug)]
pub(super) enum Act {
    /// A row, placed under `owner` when its table is a class child.
    Insert {
        entity: EntityId,
        owner: Option<EntityId>,
        scope: ScopeKey,
        aspects: Vec<(SchemaAspectId, Vec<Value>)>,
    },
    Put {
        entity: EntityId,
        aspect: SchemaAspectId,
        fields: Vec<Value>,
    },
    Remove {
        entity: EntityId,
        aspect: SchemaAspectId,
    },
    MoveScope {
        entity: EntityId,
        scope: ScopeKey,
    },
    Delete {
        entity: EntityId,
    },
}

/// Placeholders for the ids of effects a crashed commit may have enqueued.
pub(super) fn unseen_effects(count: usize) -> Vec<u64> {
    (0..count as u64).map(|at| u64::MAX - at).collect()
}

pub(super) fn intent(operation: u64) -> EffectIntent {
    EffectIntent {
        destination: 5,
        operation,
        payload: EffectPayload::Inline(InlineBytes::from_array(&operation.to_le_bytes())),
    }
}

/// Applies `act` to a transaction.
pub(super) fn apply(tx: &mut Tx, act: &Act) -> Result<(), Error> {
    match act {
        Act::Insert {
            entity,
            owner,
            scope,
            aspects,
        } => {
            let cluster = if entity.table() == DOC {
                worth_relational::cluster_of(*scope)
            } else {
                classes::cluster(*entity, *owner)
            };
            tx.insert(*entity, cluster, *scope)?;
            if let Some(owner) = owner {
                classes::adopt(tx, *entity, *owner)?;
            }
            aspects
                .iter()
                .try_for_each(|(aspect, fields)| tx.put(*entity, *aspect, fields.clone()))
        }
        Act::Put {
            entity,
            aspect,
            fields,
        } => tx.put(*entity, *aspect, fields.clone()),
        Act::Remove { entity, aspect } => tx.remove(*entity, *aspect),
        Act::MoveScope { entity, scope } => tx.move_scope(*entity, *scope),
        Act::Delete { entity } => tx.delete(*entity).map(drop),
    }
}

/// Applies `act` to model rows.
pub(super) fn apply_model(rows: &mut Rows, act: &Act) {
    match act {
        Act::Insert {
            entity,
            owner,
            scope,
            aspects,
        } => {
            rows.insert((*entity, DIR), int(scope.get() as i64));
            if let Some(owner) = owner {
                rows.insert((*entity, classes::OWNER), vec![Value::Entity(*owner)]);
            }
            for (aspect, fields) in aspects {
                rows.insert((*entity, aspect.get()), fields.clone());
            }
        }
        Act::Put {
            entity,
            aspect,
            fields,
        } => drop(rows.insert((*entity, aspect.get()), fields.clone())),
        Act::Remove { entity, aspect } => drop(rows.remove(&(*entity, aspect.get()))),
        Act::MoveScope { entity, scope } => {
            drop(rows.insert((*entity, DIR), int(scope.get() as i64)))
        }
        Act::Delete { entity } => classes::delete(rows, *entity),
    }
}

pub(super) fn of_table(rows: &Rows, table: TableId) -> Vec<EntityId> {
    entities(rows)
        .map(|(entity, _)| entity)
        .filter(|entity| entity.table() == table)
        .collect()
}

fn signed(sim: &mut Sim, span: u64) -> i64 {
    sim.rng.range(0, 2 * span) as i64 - span as i64
}

/// One random field image of a cell aspect.
pub(super) fn cell_fields(sim: &mut Sim, aspect: SchemaAspectId) -> Vec<Value> {
    let ints: Vec<i64> = match aspect {
        SPAN => {
            let low = signed(sim, 40);
            vec![low, low + sim.rng.range(0, 20) as i64]
        }
        BOX => {
            let min: Vec<i64> = (0..3).map(|_| sim.rng.range(0, 40) as i64).collect();
            let max: Vec<i64> = min
                .iter()
                .map(|at| at + sim.rng.range(0, 12) as i64)
                .collect();
            min.into_iter().chain(max).collect()
        }
        TAGS => vec![sim.rng.range(0, 7) as i64, sim.rng.range(0, 7) as i64],
        _ => vec![signed(sim, 50)],
    };
    ints.into_iter().map(Value::Int).collect()
}

pub(super) fn text(sim: &mut Sim) -> Vec<Value> {
    let words: Vec<&str> = (0..sim.rng.range(1, 4))
        .map(|_| *sim.rng.pick(&WORDS).expect("a pick from a non-empty pool"))
        .collect();
    vec![Value::text(words.join(" "))]
}

/// A pointer to a live entity of `table`, or (sometimes) to one that never
/// existed.
fn pointer(sim: &mut Sim, rows: &Rows, table: TableId) -> Vec<Value> {
    let live = of_table(rows, table);
    let target = if live.is_empty() || sim.rng.chance(1, 8) {
        EntityId::new(table, 1 << 40 | sim.rng.below(4), 0)
    } else {
        *sim.rng.pick(&live).expect("a pick from a non-empty pool")
    };
    vec![Value::Entity(target)]
}

/// A pointer from a child of `owner` into `table`: mostly within its class
/// (its owner cell, a formula of that cell), otherwise anywhere.
fn class_pointer(sim: &mut Sim, rows: &Rows, owner: EntityId, table: TableId) -> Vec<Value> {
    let kin: Vec<EntityId> = match table {
        CELL => vec![owner],
        _ => (of_table(rows, table).into_iter())
            .filter(|found| entity_of(rows.get(&(*found, classes::OWNER))) == Some(owner))
            .collect(),
    };
    match sim.rng.pick(&kin).copied() {
        Some(kin) if sim.rng.chance(3, 4) => vec![Value::Entity(kin)],
        _ => pointer(sim, rows, table),
    }
}

/// A new row of `table`; a formula or stage goes under a live cell, in its
/// scope, or is a new cell when there is none.
fn insert(sim: &mut Sim, rows: &Rows, table: TableId) -> Act {
    let cells = of_table(rows, CELL);
    let owner = match table {
        FORMULA | STAGE => match sim.rng.pick(&cells).copied() {
            Some(owner) => Some(owner),
            None => return insert(sim, rows, CELL),
        },
        _ => None,
    };
    let entity = sim.entity(table);
    let scope = match owner {
        Some(owner) => ScopeKey::new(int_of(rows.get(&(owner, DIR)), 0).unwrap_or(0) as u64),
        None if sim.rng.chance(1, 3) => PRIVATE,
        None => PUBLIC,
    };
    let aspects = match (table, owner) {
        (CELL, _) => {
            let mut aspects: Vec<_> = [VALUE, SPAN, BOX, TAGS]
                .into_iter()
                .map(|aspect| (aspect, cell_fields(sim, aspect)))
                .collect();
            if sim.rng.chance(1, 2) {
                aspects.push((NOTE, cell_fields(sim, NOTE)));
            }
            aspects
        }
        (DOC, _) => vec![(TEXT, text(sim))],
        (FORMULA, Some(owner)) => vec![
            (TARGET, class_pointer(sim, rows, owner, CELL)),
            (PARENT, vec![Value::Entity(owner)]),
            (BUCKET, int(sim.rng.index(2) as i64)),
            (AMOUNT, int(signed(sim, 50))),
        ],
        (_, Some(owner)) => vec![(UPSTREAM, class_pointer(sim, rows, owner, FORMULA))],
        (_, None) => unreachable!("a formula or stage is placed under a cell"),
    };
    Act::Insert {
        entity,
        owner,
        scope,
        aspects,
    }
}

/// A new pointer for child `entity` into `table`.
fn repoint(sim: &mut Sim, rows: &Rows, entity: EntityId, table: TableId) -> Vec<Value> {
    match entity_of(rows.get(&(entity, classes::OWNER))) {
        Some(owner) => class_pointer(sim, rows, owner, table),
        None => pointer(sim, rows, table),
    }
}

/// One random act over `rows`, which it also applies.
pub(super) fn random_act(sim: &mut Sim, rows: &mut Rows) -> Act {
    let crowded = rows.len() > 320;
    let pick = |sim: &mut Sim, rows: &Rows, table| {
        let live = of_table(rows, table);
        sim.rng.pick(&live).copied()
    };
    let choice = sim.rng.weighted(&[
        if crowded { 0 } else { 5 },
        2,
        3,
        2,
        8,
        3,
        2,
        2,
        2,
        3,
        if crowded { 8 } else { 2 },
    ]);
    let act = match choice {
        0 => Some(insert(sim, rows, CELL)),
        1 => Some(insert(sim, rows, DOC)),
        2 => Some(insert(sim, rows, FORMULA)),
        3 => Some(insert(sim, rows, STAGE)),
        4 => pick(sim, rows, CELL).map(|entity| {
            let aspect = *sim
                .rng
                .pick(&[VALUE, VALUE, SPAN, BOX, TAGS, NOTE])
                .expect("a pick from a non-empty pool");
            Act::Put {
                entity,
                aspect,
                fields: cell_fields(sim, aspect),
            }
        }),
        5 => pick(sim, rows, FORMULA).map(|entity| {
            let (aspect, fields) = match sim.rng.index(4) {
                0 => (AMOUNT, int(signed(sim, 50))),
                1 => (BUCKET, int(sim.rng.index(2) as i64)),
                _ => (TARGET, repoint(sim, rows, entity, CELL)),
            };
            Act::Put {
                entity,
                aspect,
                fields,
            }
        }),
        6 => pick(sim, rows, STAGE).map(|entity| Act::Put {
            entity,
            aspect: UPSTREAM,
            fields: repoint(sim, rows, entity, FORMULA),
        }),
        7 => pick(sim, rows, DOC).map(|entity| Act::Put {
            entity,
            aspect: TEXT,
            fields: text(sim),
        }),
        8 => pick(sim, rows, CELL).map(|entity| Act::Remove {
            entity,
            aspect: *sim
                .rng
                .pick(&[NOTE, TAGS, SPAN])
                .expect("a pick from a non-empty pool"),
        }),
        9 => pick(sim, rows, DOC).map(|entity| {
            let public = int_of(rows.get(&(entity, DIR)), 0) == Some(PUBLIC.get() as i64);
            Act::MoveScope {
                entity,
                scope: if public { PRIVATE } else { PUBLIC },
            }
        }),
        _ => {
            let table = *sim
                .rng
                .pick(&[CELL, CELL, DOC, FORMULA, STAGE])
                .expect("a pick from a non-empty pool");
            pick(sim, rows, table).map(|entity| Act::Delete { entity })
        }
    };
    let act = act.unwrap_or_else(|| insert(sim, rows, CELL));
    apply_model(rows, &act);
    act
}

pub(super) fn edit(sim: &mut Sim, step: usize, trace: &mut Trace) -> Result<BranchId, Crash> {
    let branch = sim.branch();
    let mut rows = (**sim.model.rows(branch)).clone();
    let acts: Vec<Act> = (0..sim.rng.range(1, 4))
        .map(|_| random_act(sim, &mut rows))
        .collect();
    let effect = sim.rng.chance(1, 6).then(|| intent(sim.rng.below(1 << 20)));
    let group = match sim.rng.index(6) {
        0 => Some(0),
        1 => Some(sim.rng.range(1, 3)),
        _ => None,
    };
    trace.op(
        step,
        format_args!("edit {branch:?} group={group:?} effect={effect:?} {acts:?}"),
    );
    let mut tx = must(sim.home().begin(branch, None), "begin")?;
    for act in &acts {
        must(apply(&mut tx, act), "edit")?;
    }
    let effects = usize::from(effect.is_some());
    if let Some(intent) = effect {
        tx.enqueue_effect(intent);
    }
    if let Some(group) = group {
        tx.set_undo_group(group);
    }
    let mut after = sim.model.clone();
    after.advance(
        branch,
        UNSEEN,
        rows.clone(),
        unseen_effects(effects),
        group,
        None,
    );
    let receipt = landed(sim.home().commit(tx), &after)?
        .unwrap_or_else(|error| panic!("edit refused: {error:?}"));
    sim.tally.note("commit");
    if acts.iter().any(|act| matches!(act, Act::MoveScope { entity, .. }
        if sim.model.rows(branch).contains_key(&(*entity, DIR)) && rows.contains_key(&(*entity, DIR))
        && sim.model.rows(branch).get(&(*entity, DIR)) != rows.get(&(*entity, DIR)))) {
        sim.tally.note("MoveScope");
    }
    assert_eq!(
        receipt.effects().len(),
        effects,
        "the receipt names each enqueued effect"
    );
    sim.model.land(
        branch,
        commit_of(&receipt),
        rows,
        receipt.effects().to_vec(),
        group,
    );
    Ok(branch)
}
