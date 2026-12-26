//! Integer boxes and binary64 boxes sort in different coordinates. A probe
//! in the other encoding is refused by name, where comparing the raw
//! integers would answer that nothing is there.
use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};
use worth_exec::{issue_root_work, unbounded_budget, uncancellable_token};
use worth_id::EntityId;
use worth_ptree::Aabb;

const ROW: TableId = TableId::new(40);
/// Six integer corners as written.
const CELLS: SchemaAspectId = SchemaAspectId::new(40);
const LOW: SchemaAspectId = SchemaAspectId::new(41);
/// The grid cover of a binary64 cube three wide.
const CUBE: SchemaAspectId = SchemaAspectId::new(42);

fn cover(low: i64) -> Option<([f64; 3], [f64; 3])> {
    let low = f64::from(i32::try_from(low).ok()?);
    Some(([low; 3], [low + 3.0; 3]))
}

fn quantized() -> Aabb {
    Aabb::quantize([0.0; 3], [3.0; 3]).unwrap()
}

fn integers() -> Aabb {
    Aabb::new([0; 3], [3; 3]).unwrap()
}

fn builder() -> SchemaBuilder {
    let open = FieldPolicy::Open;
    let grid = AspectDecl::fields(CUBE, ROW, &[open; 6]).projected_from(
        Box::new([LOW]),
        Some((3, |value, _| match value {
            Value::Int(low) => cover(*low),
            _ => None,
        })),
    );
    let project = DerivedDecl::new(CUBE, &[LOW], |_, inputs| {
        let [Some([Value::Int(low)])] = inputs else {
            return Ok(DerivedOutput::Absent);
        };
        let (low, high) = cover(*low).expect("a small number");
        let cover = Aabb::quantize(low, high).expect("finite corners");
        let cells = cover.min().into_iter().chain(cover.max());
        Ok(DerivedOutput::Inline(cells.map(Value::Int).collect()))
    });
    Schema::builder()
        .table(ROW)
        .aspect(AspectDecl::fields(CELLS, ROW, &[open; 6]))
        .aspect(AspectDecl::field(LOW, ROW, open))
        .aspect(grid)
        .derived(project)
        .index(IndexDecl::Spatial { aspect: CELLS })
        .index(IndexDecl::Spatial { aspect: CUBE })
}

fn mixed(answer: Result<Vec<EntityId>, Error>) {
    let refused = Error::Ptree(worth_ptree::Error::MixedEncoding);
    assert_eq!(answer.unwrap_err(), refused);
}

#[test]
fn a_probe_in_the_other_encoding_is_refused_and_never_answered_empty() {
    let db = Race::new(builder().build().unwrap());
    let row = EntityId::new(ROW, 1, 0);
    let empty = db.begin(&db.genesis, 1);
    mixed(empty.spatial(CUBE, &integers()));
    assert_eq!(empty.spatial(CUBE, &quantized()), Ok(vec![]));

    let mut seed = db.begin(&db.genesis, 2);
    seed.insert(row, 1, ScopeKey::__from_raw_storage(1))
        .unwrap();
    let cells = [0, 0, 0, 3, 3, 3].map(Value::Int).to_vec();
    seed.put(row, CELLS, cells).unwrap();
    seed.put(row, LOW, vec![Value::Int(0)]).unwrap();
    let head = db.publish(&db.genesis, &db.seal(seed), 1);
    let mut tx = db.begin(&head, 3);
    assert_eq!(tx.spatial(CELLS, &integers()), Ok(vec![row]));
    assert_eq!(tx.spatial(CUBE, &quantized()), Ok(vec![row]));
    mixed(tx.spatial(CELLS, &quantized()));
    mixed(tx.spatial(CUBE, &integers()));

    // Nor may one grid come to hold both.
    let cover = quantized();
    let cells = cover.min().into_iter().chain(cover.max());
    let other = EntityId::new(ROW, 2, 0);
    tx.insert(other, 2, ScopeKey::__from_raw_storage(1))
        .unwrap();
    tx.put(other, CELLS, cells.map(Value::Int).collect())
        .unwrap();
    mixed(tx.spatial(CELLS, &integers()));
}

/// The corners of `area` as a row stores them.
fn written(area: Aabb) -> Vec<Value> {
    let corners = area.min().into_iter().chain(area.max());
    corners.map(Value::Int).collect()
}

/// What the second of two ordered stages is answered when it probes `CELLS`
/// for `asked` after the first left `cells` there, and how often it ran. The
/// draft opens holding `opening`, all in one row lying in `scope`.
fn second_stage(
    scope: ScopeKey,
    opening: Option<Vec<Value>>,
    cells: Option<Vec<Value>>,
    asked: Aabb,
) -> (Result<Vec<EntityId>, Error>, usize) {
    let db = Race::new(builder().build().unwrap());
    let row = EntityId::new(ROW, 1, 0);
    let base = db.seeded(READABLE, |tx| {
        tx.insert(row, 1, scope).unwrap();
    });
    let mut tx = db.begin_as(actor(), &base, 2);
    if let Some(cells) = opening {
        tx.put(row, CELLS, cells).unwrap();
    }
    let workers = ExecutionRequestPolicy::Automatic(2.try_into().unwrap());
    let work = issue_root_work(workers, unbounded_budget(), uncancellable_token());
    let runs = AtomicUsize::new(0);
    let mut answer = Vec::new();
    let edited = tx.edit_fields(
        &work,
        &[false, true],
        |_, mut view, &probes| {
            if !probes {
                return Ok(None);
            }
            runs.fetch_add(1, Ordering::Relaxed);
            view.probe(CELLS, IndexQuery::Spatial(asked), None)
                .map(Some)
        },
        |mut stage, found| match (found, &cells) {
            (Some(found), _) => {
                answer = found;
                Ok(())
            }
            (None, Some(cells)) => stage.put(row, CELLS, cells.clone()),
            (None, None) => stage.remove(row, CELLS),
        },
    );
    (edited.map(|()| answer), runs.into_inner())
}

const READABLE: ScopeKey = ScopeKey::__from_raw_storage(1);
const HIDDEN: ScopeKey = ScopeKey::__from_raw_storage(2);

#[test]
fn a_box_an_earlier_stage_wrote_in_the_other_encoding_refuses_a_later_probe() {
    for (first, asked) in [(integers(), quantized()), (quantized(), integers())] {
        // The index refuses whoever may read the row that set its encoding.
        for scope in [READABLE, HIDDEN] {
            let (answer, runs) = second_stage(scope, None, Some(written(first)), asked);
            mixed(answer);
            assert_eq!(runs, 2, "answered from the empty index, then again");
        }
    }
}

#[test]
fn a_probe_refused_for_a_box_an_earlier_stage_removed_is_answered() {
    for (held, asked) in [(integers(), quantized()), (quantized(), integers())] {
        let (answer, runs) = second_stage(READABLE, Some(written(held)), None, asked);
        assert_eq!((answer, runs), (Ok(vec![]), 2));
    }
}

#[test]
fn a_distant_box_in_the_same_encoding_leaves_a_later_probe_standing() {
    let far = [
        Aabb::new([100; 3], [103; 3]).unwrap(),
        Aabb::quantize([100.0; 3], [103.0; 3]).unwrap(),
    ];
    for (distant, asked) in far.into_iter().zip([integers(), quantized()]) {
        let distant = Some(written(distant));
        let (answer, runs) = second_stage(READABLE, None, distant, asked);
        assert_eq!((answer, runs), (Ok(vec![]), 1));
    }
}
