//! Row edits: random transactions of inserts, writes, aspect removals and
//! deletes (with dangling pointers and outbound effects), applied to the
//! home and to the model alike, and racing transactions that the writer
//! fence must rebase when disjoint and refuse when they wrote one row.

use dst_court::Trace;
use worth_id::{BranchId, EntityId, SchemaAspectId, ScopeKey, TableId};
use worth_relational::{EffectIntent, EffectPayload, Error, Tx};
use worth_value::{InlineBytes, Value};

use super::model::{entities, Rows, DIR};
use super::{
    commit_of, int, landed, must, Crash, Sim, BOX, CELL, DOC, FORMULA, NOTE, PRIVATE, PUBLIC, SPAN,
    STAGE, TAGS, TARGET, TEXT, UNSEEN, UPSTREAM, VALUE,
};

pub(super) const WORDS: [&str; 6] = ["alpha", "beta", "gamma", "delta", "omega", "sigma"];

#[derive(Clone, Debug)]
pub(super) enum Act {
    Insert {
        entity: EntityId,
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

fn cluster(table: TableId) -> u64 {
    u64::from(table.get() - CELL.get()) + 1
}

/// Applies `act` to a transaction.
pub(super) fn apply(tx: &mut Tx, act: &Act) -> Result<(), Error> {
    match act {
        Act::Insert {
            entity,
            scope,
            aspects,
        } => {
            tx.insert(*entity, cluster(entity.table()), *scope)?;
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
        Act::Delete { entity } => tx.delete(*entity).map(drop),
    }
}

/// Applies `act` to model rows.
pub(super) fn apply_model(rows: &mut Rows, act: &Act) {
    match act {
        Act::Insert {
            entity,
            scope,
            aspects,
        } => {
            rows.insert((*entity, DIR), int(scope.get() as i64));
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
        Act::Delete { entity } => rows.retain(|(found, _), _| found != entity),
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
    vec![Value::Text(words.join(" "))]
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

fn insert(sim: &mut Sim, rows: &Rows, table: TableId) -> Act {
    let entity = sim.entity(table);
    let scope = if sim.rng.chance(1, 3) {
        PRIVATE
    } else {
        PUBLIC
    };
    let aspects = match table {
        CELL => {
            let mut aspects: Vec<_> = [VALUE, SPAN, BOX, TAGS]
                .into_iter()
                .map(|aspect| (aspect, cell_fields(sim, aspect)))
                .collect();
            if sim.rng.chance(1, 2) {
                aspects.push((NOTE, cell_fields(sim, NOTE)));
            }
            aspects
        }
        DOC => vec![(TEXT, text(sim))],
        FORMULA => vec![(TARGET, pointer(sim, rows, CELL))],
        _ => vec![(UPSTREAM, pointer(sim, rows, FORMULA))],
    };
    Act::Insert {
        entity,
        scope,
        aspects,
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
        5 => pick(sim, rows, FORMULA).map(|entity| Act::Put {
            entity,
            aspect: TARGET,
            fields: pointer(sim, rows, CELL),
        }),
        6 => pick(sim, rows, STAGE).map(|entity| Act::Put {
            entity,
            aspect: UPSTREAM,
            fields: pointer(sim, rows, FORMULA),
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
    let receipt = landed(sim.home().commit(tx, None), &after)?
        .unwrap_or_else(|error| panic!("edit refused: {error:?}"));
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
