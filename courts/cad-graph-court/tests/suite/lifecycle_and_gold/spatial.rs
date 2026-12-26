//! Only indexed parts require an explicit assembly reference.
use super::super::part_graph::{root_of, BOX, LABEL, LABELS_IN, PART, PARTS_IN, ROOT, SEEN, SHOWN};
use cad_graph_court::{clock, config, reader, READER};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use worth_authz::{FieldPolicy, RebacPolicy};
use worth_home::Home;
use worth_id::SchemaAspectId;
use worth_ptree::Aabb;
use worth_relational::{
    AspectDecl, DerivedDecl, DerivedOutput, IndexDecl, IndexQuery, Schema, MAIN,
};
use worth_store::{RamDisk, RamMedia};
use worth_value::Value;

const OWNER: SchemaAspectId = SchemaAspectId::new(64);
const ORIGIN: SchemaAspectId = SchemaAspectId::new(65);
const PROBED: u64 = 5;

fn schema(calls: Arc<AtomicUsize>) -> Schema {
    let open = FieldPolicy::Open;
    let grid = AspectDecl::fields(BOX, PART, &[open; 6]).projected_from(
        Box::new([ORIGIN]),
        Some((3, |value, _| {
            let Value::Int(at) = value else { return None };
            let at = f64::from(i32::try_from(*at).ok()?);
            Some(([at; 3], [at + 2.0; 3]))
        })),
    );
    let project = DerivedDecl::new(BOX, &[ORIGIN], |_, inputs| {
        let [Some([Value::Int(at)])] = inputs else {
            return Ok(DerivedOutput::Absent);
        };
        let low = f64::from(i32::try_from(*at).map_err(|_| "far origin")?);
        let cover = Aabb::quantize([low; 3], [low + 2.0; 3]).unwrap();
        let cells = cover.min().into_iter().chain(cover.max());
        Ok(DerivedOutput::Inline(cells.map(Value::Int).collect()))
    });
    let area = Aabb::quantize([0.0; 3], [10.0; 3]).unwrap();
    let shown = DerivedDecl::tracked(SHOWN, move |reads, label| {
        calls.fetch_add(1, Ordering::SeqCst);
        root_of(reads, label)?;
        let query = IndexQuery::Overlap(area, ([0.0; 3], [10.0; 3]), Vec::new());
        let hits = reads.probe_owned(PARTS_IN.owner_of(PROBED), BOX, query)?;
        Ok(DerivedOutput::Inline(vec![Value::Int(hits.len() as i64)]))
    });
    let builder = Schema::builder()
        .table(PARTS_IN.owner)
        .table(PART)
        .table(LABEL)
        .policy(LABELS_IN.inherited(PARTS_IN.inherited(RebacPolicy::new())));
    LABELS_IN
        .declare(PARTS_IN.declare(builder))
        .aspect(AspectDecl::field(OWNER, PART, open))
        .aspect(AspectDecl::field(ORIGIN, PART, open))
        .aspect(grid)
        .derived(project)
        .index(IndexDecl::Spatial { aspect: BOX })
        .partition_index(BOX, OWNER)
        .aspect(AspectDecl::field(ROOT, LABEL, open))
        .aspect(AspectDecl::field(SHOWN, LABEL, open))
        .derived(shown.reads_authored_indexes())
        .build()
        .unwrap()
}

#[test]
fn an_empty_spatial_probe_reevaluates_when_a_matching_box_arrives_in_its_cluster() {
    let calls = Arc::new(AtomicUsize::new(0));
    let schema = schema(calls.clone());
    let disk = RamDisk::new();
    let clock = clock();
    let open = || {
        Home::open(RamMedia::new(&disk), schema.clone(), config(&clock))
            .unwrap()
            .0
    };
    let home = open();
    let (label, _) = home
        .act(MAIN, |tx| {
            reader(tx)?;
            let root = PARTS_IN.create(tx, 0, SEEN)?;
            tx.put(root, OWNER, vec![Value::Entity(PARTS_IN.owner_of(0))])?;
            let label = LABELS_IN.create(tx, PROBED, SEEN)?;
            tx.put(label, ROOT, vec![Value::Entity(root)])?;
            Ok(label)
        })
        .unwrap();
    let shown = |home: &Home| {
        let view = home.view(MAIN, READER, None).unwrap();
        view.get(label, SHOWN).unwrap().unwrap().fields()[0]
            .value()
            .cloned()
    };
    assert_eq!(shown(&home), Some(Value::Int(0)));
    let evaluations = || calls.load(Ordering::SeqCst);
    assert_eq!(evaluations(), 1);
    home.checkpoint().unwrap();
    disk.crash();
    drop(home);
    let home = open();
    assert_eq!(evaluations(), 1);
    assert_eq!(shown(&home), Some(Value::Int(0)));
    let boxed = |cluster: u64, at: i64| {
        home.act(MAIN, |tx| {
            let part = PARTS_IN.create(tx, cluster, SEEN)?;
            let owner = PARTS_IN.owner_of(cluster);
            tx.put(part, OWNER, vec![Value::Entity(owner)])?;
            tx.put(part, ORIGIN, vec![Value::Int(at)])
        })
        .unwrap();
    };
    boxed(PROBED + 1, 1);
    assert_eq!(evaluations(), 1, "another cluster is not read");
    boxed(PROBED, 20);
    assert_eq!(evaluations(), 1, "outside the watched box");
    boxed(PROBED, 1);
    assert_eq!(evaluations(), 2);
    assert_eq!(shown(&home), Some(Value::Int(1)));
}
