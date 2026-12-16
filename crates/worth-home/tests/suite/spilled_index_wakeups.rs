//! A producer probing an index wakes when an indexed field moves, whatever
//! the row's other fields hold. A row whose unindexed note is long wakes
//! its readers exactly as its short twin does, live and after a cold
//! reopen.

use worth_authz::{FieldPolicy, RebacPolicy};
use worth_home::Home;
use worth_id::{EntityId, SchemaAspectId};
use worth_relational::{
    AspectDecl, DerivedDecl, DerivedOutput, IndexDecl, IndexQuery, Schema, MAIN,
    SPILL_THRESHOLD_BYTES,
};
use worth_store::RamDisk;
use worth_value::{ManualClock, Value};

use super::co_disclosure_world::{tables, CELL, CELLS, PEEK, POINTS, SHEET};
use super::fixture::{clock, open, SCOPE};

/// `[low: Int, high: Int, note: Text]` of a cell.
const SPAN: SchemaAspectId = SchemaAspectId::new(95);

/// How a cell's span is indexed and what its reader asks of the index.
#[derive(Clone, Copy, Debug)]
enum Kind {
    /// `low` alone, keyed in order: the nearest key below ten.
    Ordered,
    /// `(low, high)`, an interval: those that contain seven.
    Interval,
}

impl Kind {
    fn index(self) -> IndexDecl {
        match self {
            Self::Ordered => IndexDecl::Ordered {
                aspect: SPAN,
                field: 0,
            },
            Self::Interval => IndexDecl::Interval {
                aspect: SPAN,
                low: 0,
                high: 1,
            },
        }
    }

    fn query(self) -> IndexQuery {
        match self {
            Self::Ordered => IndexQuery::Neighbor {
                key: Value::Int(10).ordered_key().unwrap(),
                end: None,
                predecessor: true,
                inclusive: false,
            },
            Self::Interval => IndexQuery::Stab(Value::Int(7)),
        }
    }
}

fn schema(kind: Kind) -> Schema {
    let reader = DerivedDecl::tracked(PEEK, move |reads, cell| {
        let Some(sheet) = reads.follow(cell, POINTS, 0)? else {
            return Ok(DerivedOutput::Absent);
        };
        let hits = reads.probe_owned(sheet, SPAN, kind.query())?.len();
        Ok(DerivedOutput::Inline(vec![Value::UInt(hits as u64)]))
    })
    .reads_indexes();
    CELLS
        .declare(tables())
        .aspect(AspectDecl::fields(SPAN, CELL, &[FieldPolicy::Open; 3]))
        .policy(CELLS.inherited(RebacPolicy::new()))
        .index(kind.index())
        .partition_index(SPAN, POINTS)
        .derived(reader)
        .build()
        .unwrap()
}

/// What the reader counts after each move of the writer's span, the last
/// two after a cold reopen, when the writer's note is `length` bytes.
fn counts(kind: Kind, length: usize) -> Vec<u64> {
    let (disk, time) = (RamDisk::new(), clock());
    let schema = schema(kind);
    let home = open(&disk, schema.clone(), &time);
    let note = Value::text("n".repeat(length));
    let span = |low: i64, high: i64| vec![Value::Int(low), Value::Int(high), note.clone()];
    let ((reader, writer), _) = home
        .act(MAIN, |tx| {
            let sheet = tx.create_owner(SHEET, SCOPE)?;
            let mut cell = || -> Result<EntityId, worth_relational::Error> {
                let cell = tx.create_child(CELL, sheet)?;
                tx.put(cell, POINTS, vec![Value::Entity(sheet)])?;
                Ok(cell)
            };
            let (reader, writer) = (cell()?, cell()?);
            tx.put(writer, SPAN, span(4, 8))?;
            Ok((reader, writer))
        })
        .unwrap();
    let mut seen = Vec::new();
    let mut moved = |home: &Home, (low, high): (i64, i64)| {
        home.act(MAIN, |tx| tx.put(writer, SPAN, span(low, high)))
            .unwrap();
        let peek = home.begin(MAIN, None).unwrap().get(reader, PEEK).unwrap();
        let Some([Value::UInt(hits)]) = peek.as_deref() else {
            panic!("the reader counts: {peek:?}");
        };
        seen.push(*hits);
    };
    moved(&home, (12, 14));
    moved(&home, (6, 9));
    let home = reopened(&disk, home, schema, &time);
    moved(&home, (11, 13));
    moved(&home, (5, 7));
    seen
}

fn reopened(
    disk: &RamDisk,
    home: Home,
    schema: Schema,
    time: &std::sync::Arc<ManualClock>,
) -> Home {
    home.checkpoint().unwrap();
    home.close().unwrap();
    drop(home);
    open(disk, schema, time)
}

#[test]
fn an_ordered_key_beside_a_long_field_wakes_its_reader_as_beside_a_short_one() {
    let short = counts(Kind::Ordered, 64);
    assert_eq!(short, [0, 1, 0, 1]);
    assert_eq!(counts(Kind::Ordered, SPILL_THRESHOLD_BYTES), short);
}

#[test]
fn an_interval_beside_a_long_field_wakes_its_reader_as_beside_a_short_one() {
    let short = counts(Kind::Interval, 64);
    assert_eq!(short, [0, 1, 0, 1]);
    assert_eq!(counts(Kind::Interval, SPILL_THRESHOLD_BYTES), short);
}
