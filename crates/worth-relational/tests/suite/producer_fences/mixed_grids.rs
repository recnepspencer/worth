//! Integer boxes and binary64 boxes sort in different coordinates. A probe
//! in the other encoding is refused by name, where comparing the raw
//! integers would answer that nothing is there.
use super::*;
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
