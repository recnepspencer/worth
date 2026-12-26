//! A producer that asks for the first row from a key reads up to that row
//! and no further. Among equal keys the lower id is first, whichever row
//! came first, and only a change of that row wakes the producer.
use super::*;
use crate::suite::classes::Class;
use std::sync::Mutex;

const ROWS: Class = Class {
    owner: TableId::new(66),
    child: TableId::new(67),
    via: 45,
};
const SCORE: SchemaAspectId = SchemaAspectId::new(20);
const HOLDER: SchemaAspectId = SchemaAspectId::new(21);
const FIRST: SchemaAspectId = SchemaAspectId::new(22);

type Ran = Arc<Mutex<Vec<u64>>>;

const fn row(slot: u64) -> EntityId {
    EntityId::new(ROWS.child, slot, 0)
}

/// Keeps the slot of the first row from zero up, noting each run.
fn layout(ran: &Ran) -> Schema {
    let ran = ran.clone();
    let open = FieldPolicy::Open;
    let builder = Schema::builder()
        .table(ROWS.owner)
        .table(ROWS.child)
        .policy(ROWS.inherited(RebacPolicy::new()));
    ROWS.declare(builder)
        .aspect(AspectDecl::field(FIRST, ROWS.owner, open))
        .aspect(AspectDecl::field(HOLDER, ROWS.child, open))
        .aspect(AspectDecl::field(SCORE, ROWS.child, open))
        .index(IndexDecl::Ordered {
            aspect: SCORE,
            field: 0,
        })
        .partition_index(SCORE, HOLDER)
        .derived(
            DerivedDecl::tracked(FIRST, move |r, id| {
                let from_zero = IndexQuery::Neighbor {
                    key: Value::Int(0).ordered_key().unwrap(),
                    end: None,
                    inclusive: true,
                    predecessor: false,
                };
                let first = r.probe_owned_first(id, SCORE, from_zero)?;
                let slot = first.map_or(0, |row| row.slot());
                ran.lock().unwrap().push(slot);
                Ok(DerivedOutput::Inline(vec![Value::UInt(slot)]))
            })
            .reads_authored_indexes(),
        )
        .build()
        .unwrap()
}

fn score(home: &Home, slot: u64, at: i64) {
    let owner = ROWS.owner_of(1);
    home.act(MAIN, |tx| {
        if !tx.exists(row(slot))? {
            tx.insert(row(slot), 1, SCOPE)?;
            tx.relate(ROWS.via, row(slot), owner)?;
            tx.put(row(slot), HOLDER, vec![Value::Entity(owner)])?;
        }
        tx.put(row(slot), SCORE, vec![Value::Int(at)])
    })
    .unwrap();
}

/// The slots each later step ran the producer to, when rows of equal score
/// arrive in `order` and the lower then leaves. A restart may come between.
fn observe(order: [u64; 2], reopened: bool) -> [Vec<u64>; 5] {
    let (disk, ran, clock) = (RamDisk::new(), Ran::default(), clock());
    let mut home = open(&disk, layout(&ran), &clock);
    home.act(MAIN, |tx| tx.insert(ROWS.owner_of(1), 1, SCOPE))
        .unwrap();
    let taken = || std::mem::take(&mut *ran.lock().unwrap());
    assert_eq!(taken(), [0]);
    score(&home, order[0], 4);
    let first = taken();
    if reopened {
        home.checkpoint().unwrap();
        home.close().unwrap();
        drop(home);
        home = open(&disk, layout(&ran), &clock);
        assert_eq!(taken(), [0; 0], "opening ran a producer");
    }
    let steps = [(order[1], 4), (9, 4), (7, 5), (3, 6)];
    let [second, higher, loser, winner] = steps.map(|(slot, at)| {
        score(&home, slot, at);
        taken()
    });
    [first, second, higher, loser, winner]
}

#[test]
fn the_lower_of_two_equal_keys_is_first_in_either_order_of_arrival() {
    for reopened in [false, true] {
        // The higher id arrives first, and the lower takes its place.
        let falling = observe([7, 3], reopened);
        assert_eq!(falling, [vec![7], vec![3], vec![], vec![], vec![9]]);
        // The higher id arrives second, behind the row that is first.
        let rising = observe([3, 7], reopened);
        assert_eq!(rising, [vec![3], vec![], vec![], vec![], vec![9]]);
    }
}
