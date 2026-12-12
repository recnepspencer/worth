//! The step oracle. A branch is read as each audience sees it and compared
//! with the model: existence and every disclosed field (a sensitive note
//! withheld without the right), every derived output against a cold
//! recomputation, and every index — ordered, interval, spatial, multikey
//! and the ranked corpus — against a full disclosed scan of the model.

use std::collections::BTreeSet;

use worth_authz::DisclosedRow;
use worth_id::{BranchId, EntityId, SchemaAspectId};
use worth_ptree::Aabb;
use worth_relational::ReadView;
use worth_value::Value;

use super::aggregates::{self, AMOUNT, BUCKET, PARENT};
use super::classes::{result_of, staged_of};
use super::edits::WORDS;
use super::model::{entities, entity_of, int_of, Effect, Rows, DIR, READ, SENSITIVE};
use super::{
    must, Crash, Sim, ADMIN, BOX, CELL, DOC, FIRED, FORMULA, GUEST, NOTE, RESULT, SPAN, STAGE,
    STAGED, TAGS, TARGET, TEXT, UPSTREAM, VALUE,
};

type Shown = Option<Vec<Option<Value>>>;

fn shown(row: Option<DisclosedRow>) -> Shown {
    row.map(|row| {
        row.fields()
            .iter()
            .map(|field| field.value().cloned())
            .collect()
    })
}

fn aspects_of(entity: EntityId) -> &'static [SchemaAspectId] {
    match entity.table() {
        CELL => &[VALUE, SPAN, BOX, TAGS, NOTE],
        DOC => &[TEXT],
        FORMULA => &[TARGET, RESULT, PARENT, BUCKET, AMOUNT],
        STAGE => &[UPSTREAM, STAGED],
        _ => &[FIRED],
    }
}

/// The audience's rights on a row of `scope` on any branch, as the model
/// grants them.
pub(super) fn rights(sim: &Sim, principal: EntityId, scope: i64) -> u8 {
    if principal == ADMIN {
        READ | SENSITIVE
    } else {
        sim.model.guest_rights(scope)
    }
}

/// What the audience must see of `aspect` of a visible `entity`.
fn expected(rows: &Rows, entity: EntityId, aspect: SchemaAspectId, rights: u8) -> Shown {
    match aspect {
        RESULT => Some(vec![Some(Value::Int(result_of(rows, entity)))]),
        STAGED => Some(vec![Some(Value::Int(staged_of(rows, entity)))]),
        NOTE if rights & SENSITIVE == 0 => rows
            .get(&(entity, aspect.get()))
            .map(|fields| vec![None; fields.len()]),
        _ => rows
            .get(&(entity, aspect.get()))
            .map(|fields| fields.iter().cloned().map(Some).collect()),
    }
}

/// Checks `branch`'s ref and rows for both audiences, and the ledger.
pub(super) fn branch(sim: &Sim, branch: BranchId) -> Result<(), Crash> {
    let Some(model) = sim.model.branches.get(&branch) else {
        return Ok(());
    };
    let reference = must(sim.home().branch(branch), "branch")?;
    assert_eq!(reference.head(), model.head, "the head of {branch:?}");
    assert_eq!(
        reference.redo_tip(),
        model.redo,
        "the redo tip of {branch:?}"
    );
    assert_eq!(
        reference.undo_group(),
        model.group,
        "the open undo group of {branch:?}"
    );
    assert_eq!(
        reference.sharing(),
        model.sharing,
        "the sharing of {branch:?}"
    );
    assert_eq!(
        must(sim.home().protection(branch), "protection")?,
        model.protection,
        "the protection row of {branch:?}"
    );
    for principal in [ADMIN, GUEST] {
        audience(sim, branch, principal)?;
    }
    ledger(sim)
}

/// Every branch, and the ledger: what a cold open must reproduce.
pub(super) fn all(sim: &Sim) -> Result<(), Crash> {
    let listed: BTreeSet<BranchId> = must(sim.home().branches(), "branches")?
        .iter()
        .map(|reference| reference.id())
        .collect();
    assert_eq!(
        listed,
        sim.model.branches.keys().copied().collect(),
        "the branches"
    );
    sim.model
        .branches
        .keys()
        .try_for_each(|id| branch(sim, *id))
}

pub(super) fn effect_state(state: worth_relational::EffectState) -> Effect {
    use worth_relational::EffectState as S;
    match state {
        S::Pending => Effect::Pending,
        S::InFlight { .. } => Effect::InFlight,
        S::Accepted => Effect::Accepted,
        S::Completed => Effect::Completed,
        S::Uncertain => Effect::Uncertain,
        S::Failed => Effect::Failed,
        S::Cancelled => Effect::Cancelled,
    }
}

fn ledger(sim: &Sim) -> Result<(), Crash> {
    let found: Vec<(u64, Effect)> = must(sim.home().effects(), "effects")?
        .iter()
        .map(|record| {
            assert_eq!(record.origin(), sim.model.origins[&record.id()]);
            if record.origin() != worth_relational::MAIN {
                assert!(!record.is_dispatchable());
            }
            (record.id(), effect_state(record.state()))
        })
        .collect();
    let expected: Vec<(u64, Effect)> = sim
        .model
        .effects
        .iter()
        .map(|(id, state)| (*id, *state))
        .collect();
    assert_eq!(found, expected, "the effect ledger, in id order");
    Ok(())
}

pub(super) fn envelope(sim: &Sim) {
    let stats = sim.pool.stats();
    assert!(
        stats.resident_bytes <= sim.envelope.cache_bytes(),
        "resident {} over the envelope",
        stats.resident_bytes
    );
    assert!(
        stats.dirty_bytes <= sim.envelope.dirty_bytes(),
        "dirty {} over the envelope",
        stats.dirty_bytes
    );
}

fn audience(sim: &Sim, branch: BranchId, principal: EntityId) -> Result<(), Crash> {
    let view = must(sim.home().view(branch, principal, None), "view")?;
    let rows = sim.model.rows(branch).clone();
    let mut visible = Vec::new();
    for (entity, scope) in entities(&rows) {
        let rights = rights(sim, principal, scope);
        let seen = rights & READ != 0;
        assert_eq!(
            must(view.exists(entity), "exists")?,
            seen,
            "{principal:?} sees {entity:?} on {branch:?}"
        );
        for aspect in aspects_of(entity) {
            let got = shown(must(view.get(entity, *aspect), "get")?);
            let want = if seen {
                expected(&rows, entity, *aspect, rights)
            } else {
                None
            };
            if got != want {
                let inputs = witness(&view, &rows, entity, *aspect)?;
                panic!("{principal:?} reads {entity:?}/{} on {branch:?}: {got:?}, the model {want:?}{inputs}", aspect.get());
            }
        }
        if seen {
            visible.push(entity);
        }
    }
    if principal == ADMIN {
        aggregates::check(&view, &rows)?;
    }
    queries(sim, &view, &rows, &visible)
}

/// For a derived output, what the engine itself discloses of the input it
/// reads, beside the model's: a value that contradicts the engine's own
/// input is stale in the engine whatever the model holds.
fn witness(
    view: &ReadView,
    rows: &Rows,
    entity: EntityId,
    aspect: SchemaAspectId,
) -> Result<String, Crash> {
    let (pointer, input) = match aspect {
        RESULT => (TARGET, VALUE),
        STAGED => (UPSTREAM, RESULT),
        _ => return Ok(String::new()),
    };
    let Some(source) = entity_of(rows.get(&(entity, pointer.get()))) else {
        return Ok(String::new());
    };
    let engine = (
        must(view.exists(source), "exists")?,
        shown(must(view.get(source, input), "get")?),
    );
    let live = rows.contains_key(&(source, DIR));
    let model = (
        live,
        if live {
            expected(rows, source, input, READ | SENSITIVE)
        } else {
            None
        },
    );
    Ok(format!(
        "\n  its input {source:?}/{}: the engine (live, row) {engine:?}, the model {model:?}",
        input.get()
    ))
}

fn sorted(mut found: Vec<EntityId>, what: &str) -> Vec<EntityId> {
    let len = found.len();
    found.sort();
    found.dedup();
    assert_eq!(found.len(), len, "{what} answered an entity twice");
    found
}

fn ints(rows: &Rows, entity: EntityId, aspect: SchemaAspectId) -> Option<Vec<i64>> {
    let fields = rows.get(&(entity, aspect.get()))?;
    (0..fields.len())
        .map(|at| int_of(Some(fields), at))
        .collect()
}

/// Every index query against a full disclosed scan of the model.
fn queries(sim: &Sim, view: &ReadView, rows: &Rows, visible: &[EntityId]) -> Result<(), Crash> {
    let mut rng = sim.rng.clone();
    let scan = |aspect, keep: &dyn Fn(&[i64]) -> bool| -> Vec<EntityId> {
        visible
            .iter()
            .copied()
            .filter(|entity| ints(rows, *entity, aspect).is_some_and(|ints| keep(&ints)))
            .collect()
    };
    let (low, high) = (rng.range(0, 100) as i64 - 50, rng.range(0, 100) as i64 - 50);
    for (low, high) in [(i64::MIN, i64::MAX), (low.min(high), low.max(high))] {
        let found = must(
            view.ordered(VALUE, 0, Value::Int(low)..=Value::Int(high)),
            "ordered",
        )?;
        let values: Vec<i64> = found
            .iter()
            .map(|entity| ints(rows, *entity, VALUE).map_or(i64::MIN, |ints| ints[0]))
            .collect();
        assert!(
            values.windows(2).all(|pair| pair[0] <= pair[1]),
            "ordered answers in value order: {values:?}"
        );
        assert_eq!(
            sorted(found, "ordered"),
            scan(VALUE, &|ints| (low..=high).contains(&ints[0])),
            "ordered {low}..={high}"
        );
    }
    let point = rng.range(0, 100) as i64 - 50;
    let stabbed = must(view.stab(SPAN, &Value::Int(point)), "stab")?;
    assert_eq!(
        stabbed,
        scan(SPAN, &|ints| ints[0] <= point && point <= ints[1]),
        "stab {point}"
    );
    let min: Vec<i64> = (0..3).map(|_| rng.range(0, 40) as i64).collect();
    let max: Vec<i64> = min.iter().map(|at| at + rng.range(0, 16) as i64).collect();
    let query = Aabb::new([min[0], min[1], min[2]], [max[0], max[1], max[2]]).expect("a valid box");
    let meets =
        |ints: &[i64]| (0..3).all(|axis| ints[axis] <= max[axis] && min[axis] <= ints[axis + 3]);
    assert_eq!(
        must(view.spatial(BOX, &query), "spatial")?,
        scan(BOX, &meets),
        "spatial {min:?}..{max:?}"
    );
    let tag = rng.range(0, 7) as i64;
    assert_eq!(
        must(view.probe_exact(TAGS, &Value::Int(tag)), "probe_exact")?,
        scan(TAGS, &|ints| ints.contains(&tag)),
        "probe_exact {tag}"
    );
    let (first, last) = (rng.range(0, 7) as i64, rng.range(0, 7) as i64);
    let ranged = sorted(
        must(
            view.probe_range(TAGS, &Value::Int(first), &Value::Int(last)),
            "probe_range",
        )?,
        "probe_range",
    );
    assert_eq!(
        ranged,
        scan(TAGS, &|ints| ints
            .iter()
            .any(|tag| (first..=last).contains(tag))),
        "probe_range {first}..={last}"
    );
    let word = *rng.pick(&WORDS).expect("a pick from a non-empty pool");
    let limit = rng.range(1, 6) as usize;
    let matching: BTreeSet<EntityId> = visible
        .iter()
        .copied()
        .filter(|entity| matches!(rows.get(&(*entity, TEXT.get())).and_then(|fields| fields.first()), Some(Value::Text(text)) if text.split(' ').any(|token| token == word)))
        .collect();
    let ranked: Vec<EntityId> = must(view.rank(TEXT, &[word], limit), "rank")?
        .iter()
        .map(|row| row.row().entity())
        .collect();
    let ranked = sorted(ranked, "rank");
    assert_eq!(
        ranked.len(),
        limit.min(matching.len()),
        "rank {word:?} limit {limit} over {matching:?}: {ranked:?}"
    );
    assert!(
        ranked.iter().all(|entity| matching.contains(entity)),
        "rank {word:?} answered a row without the term: {ranked:?}"
    );
    Ok(())
}
