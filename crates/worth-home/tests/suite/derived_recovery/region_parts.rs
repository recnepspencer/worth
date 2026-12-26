//! A stored part holds a producer's rows and regions in the order it read
//! them. A long part takes a page of its own, and the second of two fields
//! read in succession from one row is stored without its key, so every
//! length around that boundary, with regions between two such fields, must
//! come back with the edges the producer left. So must a region whose
//! place among the reads outlived an earlier copy of it.
use super::*;
use crate::suite::classes::Class;
use std::sync::Mutex;
use worth_relational::{DerivedReads, Unproduced};

const ROWS: Class = Class {
    owner: TableId::new(64),
    child: TableId::new(65),
    via: 44,
};
const SPAN: SchemaAspectId = SchemaAspectId::new(10);
const HOLDER: SchemaAspectId = SchemaAspectId::new(11);
const LEFT: SchemaAspectId = SchemaAspectId::new(12);
const RIGHT: SchemaAspectId = SchemaAspectId::new(13);
/// How many fields a producer reads at the end, and whether it asks for
/// the first point twice.
const PLAN: SchemaAspectId = SchemaAspectId::new(14);
const SUM: SchemaAspectId = SchemaAspectId::new(15);
/// The points a producer stabs, each in a region of its own.
const POINTS: [i64; 3] = [5, 50, 500];
/// Owners with no plan. A checkpoint of so many producers stores the index
/// of their regions, which it leaves out for a handful.
const BYSTANDERS: std::ops::Range<u64> = 2..12;
const MOVED: EntityId = EntityId::new(ROWS.child, 1_000, 0);

type Ran = Arc<Mutex<Vec<i64>>>;

/// Stabs the first point before its last fields, and once more in place of
/// a first field when the plan says so, then the others between two fields.
fn layout(ran: &Ran) -> Schema {
    let ran = ran.clone();
    let open = FieldPolicy::Open;
    let builder = Schema::builder()
        .table(ROWS.owner)
        .table(ROWS.child)
        .policy(ROWS.inherited(RebacPolicy::new()));
    ROWS.declare(builder)
        .aspect(AspectDecl::fields(PLAN, ROWS.owner, &[open; 2]))
        .aspect(AspectDecl::field(LEFT, ROWS.owner, open))
        .aspect(AspectDecl::field(RIGHT, ROWS.owner, open))
        .aspect(AspectDecl::field(SUM, ROWS.owner, open))
        .aspect(AspectDecl::field(HOLDER, ROWS.child, open))
        .aspect(AspectDecl::fields(SPAN, ROWS.child, &[open; 2]))
        .index(IndexDecl::Interval {
            aspect: SPAN,
            low: 0,
            high: 1,
        })
        .partition_index(SPAN, HOLDER)
        .derived(
            DerivedDecl::tracked(SUM, move |r, id| {
                let plan = r.get(id, PLAN)?;
                let Some(&[Value::Int(fields), Value::Bool(twice)]) = plan.as_deref() else {
                    return Ok(DerivedOutput::Absent);
                };
                ran.lock().unwrap().push(fields);
                let stab = |r: &mut DerivedReads<'_, '_>, point: i64| {
                    let query = IndexQuery::Stab(Value::Int(point));
                    let found = r.probe_owned(id, SPAN, query)?.len();
                    Ok::<_, Unproduced>(1_000 * i64::try_from(found).unwrap())
                };
                let read = |r: &mut DerivedReads<'_, '_>, aspect| {
                    Ok::<_, Unproduced>(match r.get(id, aspect)?.as_deref() {
                        Some([Value::Int(n)]) => *n,
                        _ => 0,
                    })
                };
                let [first, rest @ ..] = POINTS;
                let mut sum = if twice {
                    stab(r, first)?
                } else {
                    read(r, LEFT)?
                };
                sum += read(r, RIGHT)? + stab(r, first)?;
                for n in 0..fields {
                    if n % 20 == 10
                        && let Some(point) = rest.get(usize::try_from(n / 20).unwrap())
                    {
                        sum += stab(r, *point)?;
                    }
                    sum += read(r, [LEFT, RIGHT][usize::from(n % 2 == 1)])?;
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

/// The producers each later commit ran and the sum it left, after three
/// plans the home was or was not reopened between.
fn observe(fields: i64, reopened: bool) -> Vec<(Vec<i64>, i64)> {
    let (disk, ran, clock) = (RamDisk::new(), Ran::default(), clock());
    let mut home = open(&disk, layout(&ran), &clock);
    let owner = ROWS.owner_of(1);
    home.act(MAIN, |tx| {
        for bystander in BYSTANDERS.map(|n| ROWS.owner_of(n)) {
            tx.insert(bystander, bystander.slot(), SCOPE)?;
        }
        tx.insert(owner, 1, SCOPE)?;
        tx.put(owner, LEFT, vec![Value::Int(1)])?;
        tx.put(owner, RIGHT, vec![Value::Int(1)])?;
        tx.insert(MOVED, 1, SCOPE)?;
        tx.relate(ROWS.via, MOVED, owner)?;
        tx.put(MOVED, HOLDER, vec![Value::Entity(owner)])
    })
    .unwrap();
    for twice in [false, true, false] {
        let plan = vec![Value::Int(fields), Value::Bool(twice)];
        home.act(MAIN, |tx| tx.put(owner, PLAN, plan.clone()))
            .unwrap();
        home.checkpoint().unwrap();
        assert_eq!(std::mem::take(&mut *ran.lock().unwrap()), [fields]);
        if reopened {
            home.close().unwrap();
            drop(home);
            home = open(&disk, layout(&ran), &clock);
            assert!(ran.lock().unwrap().is_empty(), "opening ran a producer");
        }
    }
    let mut seen = Vec::new();
    let mut step = |home: &Home| {
        let ran = std::mem::take(&mut *ran.lock().unwrap());
        let sum = home.begin(MAIN, None).unwrap().get(owner, SUM).unwrap();
        match sum.unwrap().as_slice() {
            [Value::Int(sum)] => seen.push((ran, *sum)),
            other => panic!("{other:?}"),
        }
    };
    for at in [5, 6, 50, 51, 500, 5, 7] {
        place(&home, at);
        step(&home);
    }
    home.act(MAIN, |tx| tx.put(owner, RIGHT, vec![Value::Int(9)]))
        .unwrap();
    step(&home);
    seen
}

#[test]
fn regions_between_fields_of_one_row_keep_their_place_in_a_part_of_any_length() {
    // With its plan, first fields and three regions, a part holds 57 to 77
    // entries. One of 65 takes a page of its own.
    for fields in 50..=70 {
        let plain = observe(fields, false);
        let sum = fields + 2;
        let run = vec![fields];
        let expected = [
            (run.clone(), sum + 1_000),
            (run.clone(), sum),
            (run.clone(), sum + 1_000),
            (run.clone(), sum),
            (run.clone(), sum + 1_000),
            (run.clone(), sum + 1_000),
            (run.clone(), sum),
            (run, sum + 8 * (1 + fields / 2)),
        ];
        assert_eq!(plain, expected, "{fields} fields");
        assert_eq!(observe(fields, true), plain, "{fields} fields, reopened");
    }
}
