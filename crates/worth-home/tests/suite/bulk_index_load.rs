//! Run this same fixture on both revisions. Stage identical rows before
//! timing the single commit and count persisted nodes at one checkpoint.

use std::io::Write;

use worth_authz::FieldPolicy;
use worth_relational::{cluster_of, AspectDecl, IndexDecl, Schema, MAIN};
use worth_store::RamDisk;
use worth_value::{Clock, SystemClock, Value};

use super::fixture::{clock, open, BOUNDS, LABEL, NODE, NOTE, READINGS, SCOPE};

const INDEXES: [IndexDecl; 4] = [
    IndexDecl::Spatial { aspect: BOUNDS },
    IndexDecl::Interval {
        aspect: READINGS,
        low: 0,
        high: 1,
    },
    IndexDecl::Multikey { aspect: LABEL },
    IndexDecl::Text {
        aspect: NOTE,
        field: 0,
    },
];

#[test]
#[ignore = "release comparison of single-commit index upkeep"]
fn bulk_index_load() {
    let path = std::env::var_os("WORTH_INDEX_REPORT")
        .expect("set WORTH_INDEX_REPORT to a new report path");
    let mut report = std::fs::File::create_new(path).expect("create benchmark report");
    let timer = SystemClock::new();
    for index in INDEXES {
        let width = match index.aspect() {
            BOUNDS => 6,
            READINGS => 2,
            LABEL => 3,
            _ => 1,
        };
        let schema = Schema::builder()
            .table(NODE)
            .aspect(AspectDecl::fields(
                index.aspect(),
                NODE,
                &vec![FieldPolicy::Open; width],
            ))
            .index(index)
            .build()
            .unwrap();
        for run in 1..=3 {
            let home = open(&RamDisk::new(), schema.clone(), &clock());
            let mut tx = home.begin(MAIN, None).unwrap();
            for i in 0..3072 {
                let id = tx.create(NODE, cluster_of(SCOPE), SCOPE).unwrap();
                let x = i * 128;
                let fields = match index.aspect() {
                    BOUNDS => [x, 0, 0, x + 15, 10, 5].map(Value::Int).to_vec(),
                    READINGS => vec![Value::Int(x), Value::Int(x + 500)],
                    LABEL => [i % 31, 100 + i % 173, 1000 + i].map(Value::Int).to_vec(),
                    _ => vec![Value::text(format!(
                        "project {} task {i} open task review",
                        i % 137
                    ))],
                };
                tx.put(id, index.aspect(), fields).unwrap();
            }
            let start = timer.monotonic();
            home.commit(tx).into_result().unwrap();
            let elapsed = timer.monotonic().saturating_duration_since(start);
            home.checkpoint().unwrap();
            writeln!(
                report,
                "{index:?} run={run} ns={} persists={}",
                elapsed.as_nanos(),
                home.tree_persists().unwrap()
            )
            .unwrap();
        }
    }
}
