//! A stored part holds a producer's rows and regions in the order it read
//! them. A long part takes a page of its own, and the second of two fields
//! read in succession from one row is stored without its key, so every
//! length around that boundary, with regions between two such fields, must
//! come back with the edges the producer left.
use super::*;
use crate::suite::classes::Class;
use std::sync::Mutex;

const ROWS: Class = Class {
    owner: TableId::new(64),
    child: TableId::new(65),
    via: 44,
};
const SPAN: SchemaAspectId = SchemaAspectId::new(10);
const HOLDER: SchemaAspectId = SchemaAspectId::new(11);
const FIRST: SchemaAspectId = SchemaAspectId::new(12);
const SECOND: SchemaAspectId = SchemaAspectId::new(13);
const FIELDS: SchemaAspectId = SchemaAspectId::new(14);
const SUM: SchemaAspectId = SchemaAspectId::new(15);
/// The points a producer stabs, each in a region of its own.
const POINTS: [i64; 3] = [5, 50, 500];

const fn read_row(n: u64) -> EntityId {
    EntityId::new(ROWS.child, n, 0)
}
const MOVED: EntityId = read_row(1_000);

fn integer(fields: Option<&[Value]>) -> i64 {
    match fields {
        Some([Value::Int(n)]) => *n,
        _ => 0,
    }
}

type Ran = Arc<Mutex<Vec<u64>>>;

/// Sums `FIELDS` fields, two to a row, stabbing each point between the two
/// fields of one row.
fn layout(ran: &Ran) -> Schema {
    let ran = ran.clone();
    let open = FieldPolicy::Open;
    let builder = Schema::builder()
        .table(ROWS.owner)
        .table(ROWS.child)
        .policy(ROWS.inherited(RebacPolicy::new()));
    ROWS.declare(builder)
        .aspect(AspectDecl::field(FIELDS, ROWS.owner, open))
        .aspect(AspectDecl::field(SUM, ROWS.owner, open))
        .aspect(AspectDecl::field(HOLDER, ROWS.child, open))
        .aspect(AspectDecl::field(FIRST, ROWS.child, open))
        .aspect(AspectDecl::field(SECOND, ROWS.child, open))
        .aspect(AspectDecl::fields(SPAN, ROWS.child, &[open; 2]))
        .index(IndexDecl::Interval {
            aspect: SPAN,
            low: 0,
            high: 1,
        })
        .partition_index(SPAN, HOLDER)
        .derived(
            DerivedDecl::tracked(SUM, move |r, id| {
                let fields = integer(r.get(id, FIELDS)?.as_deref()).unsigned_abs();
                ran.lock().unwrap().push(fields);
                let mut sum = 0;
                for n in 0..fields {
                    let aspect = [FIRST, SECOND][usize::from(n % 2 == 1)];
                    if let (1 | 21 | 41, Some(point)) = (n, POINTS.get(n as usize / 20)) {
                        let query = IndexQuery::Stab(Value::Int(*point));
                        sum += 1_000 * r.probe_owned(id, SPAN, query)?.len() as i64;
                    }
                    sum += integer(r.get(read_row(n / 2), aspect)?.as_deref());
                }
                Ok(DerivedOutput::Inline(vec![Value::Int(sum)]))
            })
            .reads_authored_indexes(),
        )
        .build()
        .unwrap()
}

fn place(home: &Home, at: i64) {
    let span = vec![Value::Int(at), Value::Int(at)];
    home.act(MAIN, |tx| tx.put(MOVED, SPAN, span.clone()))
        .unwrap();
}

/// The producers each later commit ran and the sum it left, after a
/// checkpoint the home was or was not reopened from.
fn observe(fields: u64, reopened: bool) -> Vec<(Vec<u64>, i64)> {
    let (disk, ran, clock) = (RamDisk::new(), Ran::default(), clock());
    let mut home = open(&disk, layout(&ran), &clock);
    let owner = ROWS.owner_of(1);
    home.act(MAIN, |tx| {
        tx.insert(owner, 1, SCOPE)?;
        let count = i64::try_from(fields).unwrap();
        tx.put(owner, FIELDS, vec![Value::Int(count)])?;
        for id in (0..40).map(read_row).chain([MOVED]) {
            tx.insert(id, 1, SCOPE)?;
            tx.relate(ROWS.via, id, owner)?;
            tx.put(id, HOLDER, vec![Value::Entity(owner)])?;
            tx.put(id, FIRST, vec![Value::Int(1)])?;
            tx.put(id, SECOND, vec![Value::Int(1)])?;
        }
        Ok(())
    })
    .unwrap();
    home.checkpoint().unwrap();
    ran.lock().unwrap().clear();
    if reopened {
        home.close().unwrap();
        drop(home);
        home = open(&disk, layout(&ran), &clock);
        assert!(ran.lock().unwrap().is_empty(), "opening ran a producer");
    }
    let sum = |home: &Home| {
        let sum = home.begin(MAIN, None).unwrap().get(owner, SUM).unwrap();
        match sum.unwrap().as_slice() {
            [Value::Int(sum)] => *sum,
            other => panic!("{other:?}"),
        }
    };
    let mut seen = Vec::new();
    let mut step = |home: &Home| seen.push((std::mem::take(&mut *ran.lock().unwrap()), sum(home)));
    for at in [5, 6, 50, 51, 500, 5, 7] {
        place(&home, at);
        step(&home);
    }
    // The last field read, and one no producer read.
    let last = fields - 1;
    let aspect = [FIRST, SECOND][usize::from(last % 2 == 1)];
    for row in [last / 2, 39] {
        home.act(MAIN, |tx| {
            tx.put(read_row(row), aspect, vec![Value::Int(9)])
        })
        .unwrap();
        step(&home);
    }
    seen
}

#[test]
fn regions_between_fields_of_one_row_keep_their_place_in_a_part_of_any_length() {
    // With its count and three regions, a part holds 58 to 70 entries.
    for fields in 54..=66 {
        let plain = observe(fields, false);
        let sum = i64::try_from(fields).unwrap();
        let (run, still) = (vec![fields], Vec::new());
        let expected = [
            (run.clone(), sum + 1_000),
            (run.clone(), sum),
            (run.clone(), sum + 1_000),
            (run.clone(), sum),
            (run.clone(), sum + 1_000),
            (run.clone(), sum + 1_000),
            (run.clone(), sum),
            (run, sum + 8),
            (still, sum + 8),
        ];
        assert_eq!(plain, expected, "{fields} fields");
        assert_eq!(observe(fields, true), plain, "{fields} fields, reopened");
    }
}
